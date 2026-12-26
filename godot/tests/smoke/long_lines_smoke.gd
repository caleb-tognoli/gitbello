extends SmokeTest
## A line of 9,000 columns goes to its end in every view that shows a file's
## text: Changes unified and side by side, the resolver, Files, History,
## Compare, the blame and Search's preview read the columns on screen, and at
## the line's end a double-click selects a word that copies whole. Find in
## file goes there and marks the match, and typing there lands.
## Builds its own repository in the fixtures folder. Skipped without
## `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILE: String = "wide.js"
## The last word of the committed long line, and of the edited one.
const OLD_END: String = "zebra_old"
const NEW_END: String = "zebra_new"

var _repo: String = ""
var _view: WorktreeView = null
var _session: RepoSession = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("long_lines_smoke: no --fixtures, skipped")
		return
	_repo = fixtures.path_join("long-lines")
	_build_repo()
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	_view = main.open_repo(_repo).active_view()
	_session = _view.session
	expect(await wait_until(func() -> bool: return _session.is_ready() and _session.change_count() == 2), "the repository loads")

	await _check_changes()
	await _check_resolver()
	await _check_files()
	await _check_history()
	await _check_compare()
	await _check_blame()
	await _check_search()
	main.queue_free()
	await get_tree().process_frame


## Unified and side by side: both ends, Find, and typing after the word.
func _check_changes() -> void:
	_view.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = _view.changes()
	var panel: DiffPanel = changes.diff_panel()
	var diff: DiffView = panel.view()
	expect(changes.reveal_path(FILE), "wide.js is selected")
	panel.choose_mode("unified")
	expect(await wait_until(func() -> bool: return not diff.side_by_side and _row(diff, 0, NEW_END) >= 0), "its diff loads")
	await _check_end(diff, 0, OLD_END, "unified, the removed line")
	await _check_end(diff, 0, NEW_END, "unified, the added line")

	panel.choose_mode("split")
	expect(await wait_until(func() -> bool: return diff.side_by_side and _row(diff, 1, NEW_END) >= 0), "side by side")
	await _check_end(diff, 0, OLD_END, "the left side")
	await _check_end(diff, 1, NEW_END, "the right side")
	panel.choose_mode("unified")
	expect(await wait_until(func() -> bool: return not diff.side_by_side and _row(diff, 0, NEW_END) >= 0), "unified again")

	diff.set_h_scroll(0.0)
	diff.find.open()
	diff.find.field().set_text(NEW_END)
	expect(await wait_until(func() -> bool: return diff.find.count_text() == "1/1"), "Find finds it: %s" % diff.find.count_text())
	await _drawn(diff)
	var row: int = _row(diff, 0, NEW_END)
	var width: int = diff._line_length(row, 0)
	expect(diff.h_scroll() > 0.0, "and scrolls to it")
	expect_eq(Array(diff.line(row).get("found", PackedInt32Array()) as PackedInt32Array),
			[width - NEW_END.length() - 2, width - 2], "marked where it is")
	diff.find.close()

	_click(diff, row, 0, width)
	expect(await wait_until(func() -> bool: return bool(_session.draft_status().get("ready", false))), "the draft loads")
	press("End")
	press("Ctrl+Left")
	press("Ctrl+Left")
	expect_eq(diff.editor.caret(), Vector2i(1, width - 2 - NEW_END.length()), "Ctrl+Left goes to the word")
	press("End")
	type_text("!")
	expect(await wait_until(func() -> bool: return _session.draft_line_text(1).ends_with(NEW_END + "];!")), "typing lands at the end")
	expect(await wait_until(func() -> bool:
		var at: int = _row(diff, 0, NEW_END, "];!")
		return at >= 0 and diff.selection_caret() == Vector2i(at, width + 1)), "the caret after it")
	_session.discard_draft()
	expect(await wait_until(func() -> bool: return _row(diff, 0, NEW_END) >= 0), "discarded")


func _check_resolver() -> void:
	var changes: ChangesView = _view.changes()
	var diff: DiffView = changes.diff_panel().view()
	expect(changes.reveal_path("both.txt"), "the conflicted file is selected")
	expect(await wait_until(func() -> bool: return changes.has_conflict_blocks() and _row(diff, 0, "zebra_theirs", "") >= 0),
			"the resolver shows it")
	await _check_end(diff, 0, "zebra_ours", "the resolver's ours", "")
	await _check_end(diff, 0, "zebra_theirs", "the resolver's theirs", "")


func _check_files() -> void:
	_view.open_in_files(FILE)
	var diff: DiffView = _view.files_view().panel().view()
	expect(await wait_until(func() -> bool: return diff.is_visible_in_tree() and _row(diff, 0, NEW_END) >= 0), "Files shows it")
	await _check_end(diff, 0, NEW_END, "Files")


func _check_history() -> void:
	_view.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = _view.history().details()
	details.show_commit(_git(["rev-parse", "main~1"]).strip_edges())
	var diff: DiffView = details.diff_panel().view()
	expect(await wait_until(func() -> bool: return diff.is_visible_in_tree() and _row(diff, 0, OLD_END) >= 0), "History shows it")
	await _check_end(diff, 0, OLD_END, "History")


func _check_compare() -> void:
	_view.open_compare("main~2", "main~1", false)
	var diff: DiffView = _view.compare().diff_panel().view()
	expect(await wait_until(func() -> bool: return diff.is_visible_in_tree() and _row(diff, 0, OLD_END) >= 0), "Compare shows it")
	await _check_end(diff, 0, OLD_END, "Compare")


func _check_blame() -> void:
	_view.open_file_history(FILE)
	var blame: DiffView = _view.file_view().blame_view()
	expect(await wait_until(func() -> bool: return blame.is_visible_in_tree() and _row(blame, 0, NEW_END) >= 0), "the blame shows it")
	await _check_end(blame, 0, NEW_END, "the blame")


func _check_search() -> void:
	_view.show_view(WorktreeView.View.SEARCH)
	var search: SearchView = _view.search()
	search.field().set_text(NEW_END)
	search.run_now()
	var preview: DiffView = search.preview()
	expect(await wait_until(func() -> bool: return preview.is_visible_in_tree() and _row(preview, 0, NEW_END) >= 0),
			"Search previews it")
	await _drawn(preview)
	expect(preview.h_scroll() > 0.0, "scrolled to the match")
	var row: int = _row(preview, 0, NEW_END)
	var width: int = preview._line_length(row, 0)
	expect_eq(Array(preview.line(row).get("marks", PackedInt32Array()) as PackedInt32Array),
			[width - NEW_END.length() - 2, width - 2], "and marked")
	await _check_end(preview, 0, NEW_END, "Search's preview")


## Scrolls `diff` to the end of the line that ends with `word` and `tail`:
## its rows hold the columns on screen, a part of the line, and a
## double-click selects the word.
func _check_end(diff: DiffView, side: int, word: String, where: String, tail: String = "];") -> void:
	var row: int = _row(diff, side, word, tail)
	expect(row >= 0, "%s: the line shows" % where)
	if row < 0:
		return
	var width: int = diff._line_length(row, side)
	expect(width > 9000, "%s: the whole line is there: %d" % [where, width])
	diff.scroll_to_row(row)
	diff.set_h_scroll((width - 20) * diff._char_width)
	await _drawn(diff)
	var data: Dictionary = diff.side_line(row, side)
	expect(int(data.get("at", 0)) > 0 and String(data["text"]).ends_with(word + tail),
			"%s: its end is read once it shows, from column %d" % [where, int(data.get("at", 0))])
	expect(String(data["text"]).length() < 4000, "%s: the end alone" % where)
	_click(diff, row, side, width - tail.length() - 3)
	_click(diff, row, side, width - tail.length() - 3, false)
	expect_eq(diff.selected_text(), word, "%s: a double-click selects the last word" % where)


## Waits until the rows on screen were read and drawn.
func _drawn(diff: DiffView) -> void:
	diff.queue_redraw()
	await get_tree().process_frame
	await get_tree().process_frame


## The row whose long line ends with `word` and `tail` on `side`, or -1.
func _row(diff: DiffView, side: int, word: String, tail: String = "];") -> int:
	var end: String = word + tail
	for row: int in diff.row_count():
		var width: int = diff._line_length(row, side)
		if width > 9000 and diff.text_range(row, side, width - end.length(), width) == end:
			return row
	return -1


## A left click at column `column` of `row` on `side`; without `fresh` it
## counts with the click before.
func _click(diff: DiffView, row: int, side: int, column: int, fresh: bool = true) -> void:
	if fresh:
		diff._last_click_msec = 0
	var skip: int = int(diff.h_scroll() / diff._char_width)
	var at: Vector2 = Vector2(diff.text_left(side) + (column - skip) * diff._char_width + 1.0,
			diff.row_top(row) - diff.scroll_offset() + diff.row_height() / 2.0)
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = at
		event.button_mask = MOUSE_BUTTON_MASK_LEFT if pressed else 0
		diff._gui_input(event)


## main: "Start", "Wide" (wide.js) and "Ours", in a merge stopped on
## both.txt; wide.js then changed at its long line's end.
func _build_repo() -> void:
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(["init", "-q", "-b", "main"])
	_git(["config", "user.name", "Smoke"])
	_git(["config", "user.email", "s@example.com"])
	_git(["config", "core.autocrlf", "false"])
	write_file(_repo.path_join("both.txt"), "top\nbase\nbottom\n")
	_git(["add", "-A"])
	_git(["commit", "-qm", "Start"])
	write_file(_repo.path_join(FILE), _wide(OLD_END))
	_git(["add", "-A"])
	_git(["commit", "-qm", "Wide"])
	_git(["checkout", "-qb", "topic"])
	write_file(_repo.path_join("both.txt"), "top\n%szebra_theirs\nbottom\n" % "their word ".repeat(900))
	_git(["commit", "-qam", "Theirs"])
	_git(["checkout", "-q", "main"])
	write_file(_repo.path_join("both.txt"), "top\n%szebra_ours\nbottom\n" % "our word ".repeat(1100))
	_git(["commit", "-qam", "Ours"])
	_git(["merge", "-q", "topic"], false)
	write_file(_repo.path_join(FILE), _wide(NEW_END))


## Three lines, the middle one indented by a tab and ending with `word`.
func _wide(word: String) -> String:
	return "// words\n\tconst words = [%s%s];\n// end\n" % ["item, ".repeat(1600), word]


func _git(args: Array, works: bool = true) -> String:
	var output: Array = []
	var all: PackedStringArray = PackedStringArray(["-C", _repo])
	all.append_array(PackedStringArray(args))
	var code: int = OS.execute("git", all, output, true)
	expect((code == 0) == works, "git %s: %s" % [" ".join(PackedStringArray(args)), output])
	return String(output[0]) if not output.is_empty() else ""
