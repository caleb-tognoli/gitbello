extends SmokeTest
## Find in file. Ctrl+F in the Changes diff opens the find bar (the list
## keeps its filter); typing counts the matches over the whole file, folded
## gaps included, and lands on the first from the caret; Enter opens the gap
## a match sits in and shows it, F3 and Shift+F3 step and wrap, the options
## narrow the matches, side by side counts the same, another file is
## searched with the bar still open, and Escape leaves the caret (editing)
## at the match. Then the Blame: Ctrl+F finds in its lines. Fixture
## `repo-22`; GDScript only writes find.txt and notes.txt, the app runs git.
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
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	# app.txt and notes.txt come with the fixture.
	expect(await wait_until(func() -> bool: return session.change_count() == 3), "find.txt is a new change")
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

	# The options: Match case leaves out L10, Whole word keeps only l1.
	find.field().set_option("match_case", true)
	expect(await wait_until(func() -> bool: return find.match_count() == 12), "Match case: %d" % find.match_count())
	find.field().set_option("whole_word", true)
	expect(await wait_until(func() -> bool: return find.match_count() == 1), "Whole word: %d" % find.match_count())
	find.field().set_option("match_case", false)
	find.field().set_option("whole_word", false)
	find.field().set_text("nothing here")
	expect(await wait_until(func() -> bool: return find.count_text() == tr("No matches")), "no match says so")

	# Side by side: the same count.
	find.field().set_text("l1")
	expect(await wait_until(func() -> bool: return find.match_count() == 13), "13 again")
	_diff.side_by_side = true
	expect(await wait_until(func() -> bool: return find.match_count() == 13 and find.current_index() >= 0),
			"side by side counts the same: %d" % find.match_count())
	# An unchanged line shows on both sides but is tinted on the right only,
	# where it is counted.
	var right_tints: int = 0
	for split_row: int in _diff.row_count():
		var data: Dictionary = _diff.row_data(split_row)
		var left: Dictionary = data.get("left", {})
		var right: Dictionary = data.get("right", {})
		expect(not (int(left.get("kind", -1)) == DiffView.KIND_CONTEXT and left.has("found")),
				"row %d: no tint on an unchanged line's left side" % split_row)
		if int(right.get("kind", -1)) == DiffView.KIND_CONTEXT and right.has("found"):
			right_tints += 1
	expect(right_tints > 0, "unchanged lines are tinted on the right")
	_diff.side_by_side = false
	expect(await wait_until(func() -> bool: return find.match_count() == 13), "and unified again")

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
