extends SmokeTest
## Back and Forward (docs/UX.md): jumps and changes of view over every view
## and two worktrees, then Back to the start and Forward to the end, each
## place as it was left; rows gone through with the keys are no step; the
## definition opened in Files with Enter and the way back to its panel; the
## keys in a diff, a text field and the Definitions tab, and the mouse's side
## buttons; unsaved typing asks, and Cancel stays; a worktree that is gone is
## passed over. Builds its own repository. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const CHANGES: WorktreeView.View = WorktreeView.View.CHANGES
const HISTORY: WorktreeView.View = WorktreeView.View.HISTORY
const SHELVES: WorktreeView.View = WorktreeView.View.SHELVES
const COMPARE: WorktreeView.View = WorktreeView.View.COMPARE
const FILE: WorktreeView.View = WorktreeView.View.FILE
const SEARCH: WorktreeView.View = WorktreeView.View.SEARCH
const FILES: WorktreeView.View = WorktreeView.View.FILES

var _main: Main = null
var _page: RepoTab = null
var _view: WorktreeView = null
var _session: RepoSession = null
var _first: String = ""
var _head: String = ""
## The places of the walk, in order: `[name, spot]`.
var _walked: Array[Array] = []


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("steps_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("steps")
	var linked: String = fixtures.path_join("steps-linked")
	_build_repo(repo, linked)
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	_page = _main.open_repo(repo)
	_view = _page.active_view()
	_session = _view.session
	expect(await wait_until(func() -> bool:
		return _session.is_ready() and _session.change_index("app.gd") >= 0 and _session.shelves().size() == 1),
			"the repository loads")

	await _check_definition()
	await _check_rows()
	await _check_walk(linked)
	await _check_cards()
	await _check_keys()
	await _check_unsaved()
	await _check_gone(repo, linked)
	while _main.tab_count() > 0:
		_main.close_tab(0)
	_main.queue_free()
	await get_tree().process_frame


## Enter on a definition: Files on its name; Back to the panel, Forward again.
func _check_definition() -> void:
	expect(not Actions.is_enabled(&"nav.forward"), "nowhere to go forward to at first")
	_view.show_view(CHANGES)
	var diff: DiffView = await _changed("app.gd", "helper()")
	diff.grab_focus()
	var row: int = _row_of(diff, "helper()")
	diff.put_caret_on(row, "helper")
	press("F12")
	var tab: DefinitionsTab = _view.definitions_tab()
	expect(tab != null and await wait_until(func() -> bool: return not tab.menu_row().is_empty()), "F12 finds helper")
	expect_eq(_view.view, CHANGES, "in the panel")
	expect(await wait_until(func() -> bool: return tab.list().has_focus()), "which takes the keyboard")

	# In the panel's code the name shown leads nowhere, another one is followed.
	var code: DiffView = tab.code()
	expect(await wait_until(func() -> bool: return code.row_count() > 1), "its code shows")
	code.grab_focus()
	code.put_caret_on(_row_of(code, "func helper"), "helper")
	expect(not Actions.is_enabled(&"definition.open"), "the name shown is not looked up again")
	expect(Actions.is_enabled(&"definition.uses"), "but its uses are")
	var at: Vector2 = code.text_position(_row_of(code, "func helper"), 6)
	_click(code, at, true)
	expect(not tab.can_go_back() and code.marked_name().is_empty(), "nor with a Ctrl+click")
	code.put_caret_on(_row_of(code, "deeper()"), "deeper")
	press("F12")
	expect(await wait_until(func() -> bool:
		return String(tab.info()["name"]) == "deeper" and not tab.menu_row().is_empty()), "another name is followed")
	press("Alt+Left")
	expect(await wait_until(func() -> bool:
		return String(tab.info()["name"]) == "helper" and not tab.menu_row().is_empty()),
			"Alt+Left returns to the name before")
	expect_eq(_view.view, CHANGES, "in the panel first")

	tab.list().grab_focus()
	press("Enter")
	expect_eq(_view.view, FILES, "Enter opens Files")
	var text: DiffView = _view.files_view().panel().view()
	expect(await _in_files("lib.gd", 3), "on the definition's line")
	expect_eq(text.caret_name().get("name", ""), "helper", "the caret on the name")
	expect(text.has_focus() and text.caret_shown(), "where the keys are")
	expect_eq(_view.name_target().get("name", ""), "helper", "F12 there finds it")
	press("Alt+Left")
	expect_eq(_view.view, CHANGES, "Alt+Left returns to Changes")
	expect(await wait_until(func() -> bool: return tab.list().has_focus()), "to the panel")
	expect_eq(String(tab.info()["name"]), "helper", "still on the name")
	expect_eq(diff.cursor, row, "the diff on its line")
	press("Alt+Right")
	expect(_view.view == FILES and await _in_files("lib.gd", 3), "Alt+Right goes on again")
	expect(not Actions.is_enabled(&"nav.forward"), "which was the last")

	# A commit's definition opens as that commit has it.
	_view.files_view().close()
	_view.show_in_history(_head, true, "app.gd")
	var details: CommitDetails = _view.history().details()
	expect(await wait_until(func() -> bool:
		return details.shown_file() == "app.gd" and details.commit_oid() == _head), "HEAD's app.gd")
	_view.find_definition({"name": "helper", "path": "app.gd", "source": _head, "line": 4, "column": 1})
	expect(await wait_until(func() -> bool: return not _view.definition_row().is_empty()), "its helper")
	_view.definitions_tab().list().row_activated.emit(0)
	expect(await _in_files("lib.gd", 3), "opens in Files")
	expect_eq(_view.files_view().version(), _head, "in the commit's version")
	press("Alt+Left")
	expect_eq(_view.view, HISTORY, "and back")
	_view.files_view().close()


## Commits, changed files and Files' tree gone through with the keys are no
## step; a click in the tree is.
func _check_rows() -> void:
	_view.show_view(HISTORY)
	var commits: CommitList = _view.history().commit_list()
	commits.grab_focus()
	commits.select_only(0)
	var before: Dictionary = _page._next_place(false)
	press("Down")
	press("Down")
	expect(commits.cursor > 0, "the keys go through the commits")
	expect_eq(_page._next_place(false), before, "which are no steps")
	var files: FilesView = _view.files_view()
	_view.open_in_files("app.gd")
	expect(await _in_files("app.gd"), "Files")
	var list: FilesTreeList = files.list()
	list.grab_focus()
	before = _page._next_place(false)
	press("Down")
	expect(files.current_path() != "app.gd", "Down shows the next file")
	expect_eq(_page._next_place(false), before, "no step either")
	expect(await _in_files(files.current_path()), "it loads")
	var left: String = files.current_path()
	_click(list, Vector2(60.0, list.row_top(list.shown_row_of("util.gd")) + 4.0))
	expect_eq(files.current_path(), "util.gd", "a click shows its file")
	expect_eq(String(_page._next_place(false)["state"]["shown"]["path"]), left, "and is a step")
	files.close()


## A walk over the views and into the other worktree, back and forward.
func _check_walk(linked: String) -> void:
	_view.show_view(CHANGES)
	var diff: DiffView = await _changed("app.gd", "helper()")
	diff.select_only(_row_of(diff, "last()"))
	_walked.clear()
	_note("Changes on a line")
	_view.open_in_files("lib.gd", "", 40)
	expect(await _in_files("lib.gd", 40), "lib.gd at line 40")
	_note("Files at a line")
	_view.open_in_files("util.gd")
	expect(await _in_files("util.gd"), "util.gd")
	_note("another file")
	_view.show_in_history(_head, true, "lib.gd")
	var details: CommitDetails = _view.history().details()
	expect(await wait_until(func() -> bool:
		return details.commit_oid() == _head and details.shown_file() == "lib.gd" \
				and details.shown_view().row_count() > 0), "HEAD's lib.gd")
	details.shown_view().select_only(3)
	_note("a commit's file at a line")
	_view.history().reveal_commit(_first, true, "util.gd")
	expect(await wait_until(func() -> bool:
		return details.commit_oid() == _first and details.shown_file() == "util.gd" \
				and details.shown_view().row_count() > 0), "the first commit's util.gd")
	_note("another commit")
	_view.open_file_history("lib.gd", "", "", 5)
	var history: FileView = _view.file_view()
	expect(await wait_until(func() -> bool:
		return history.blame_view().is_visible_in_tree() and history.blame_view().cursor == 5), "lib.gd's blame")
	_note("the blame at a line")
	history.blame_version(_first, 3)
	expect(await wait_until(func() -> bool:
		return history.shown_version() == _first and history.blame_view().cursor == 3), "an older version")
	_note("an older version")
	_view.open_compare(_first, _head, false)
	var compare: CompareView = _view.compare()
	expect(await wait_until(func() -> bool: return compare.file_list().row_count() > 1), "a comparison")
	compare.file_list().select_only(compare.file_list().shown_row_of("lib.gd"))
	expect(await wait_until(func() -> bool:
		return compare.shown_file() == "lib.gd" and compare.shown_view().row_count() > 0), "of lib.gd")
	compare.shown_view().select_only(2)
	_note("Compare")
	_view.open_search("helper", {}, PackedStringArray(["lib.gd"]))
	var search: SearchView = _view.search()
	expect(await wait_until(func() -> bool:
		return String(search.selected_match().get("path", "")) == "lib.gd"), "a search")
	_note("a search")
	_view.open_search("deeper", {"oid": _first, "subject": "Start"}, PackedStringArray())
	expect(await wait_until(func() -> bool:
		return search.searched_rev() == _first and not search.selected_match().is_empty()), "another, in a commit")
	_note("another search")
	_view.show_view(SHELVES)
	expect(await wait_until(func() -> bool: return _view.changes().selected_shelf_file() == "util.gd" \
			and _view.focused_diff().row_count() > 0), "the shelf")
	_note("Shelves")
	_page.show_worktree(linked)
	var other: WorktreeView = _page.active_view()
	expect(other != _view and await wait_until(func() -> bool:
		return other.session.is_ready() and other.view == SHELVES and other.changes().selected_shelf_file() == "util.gd" \
				and other.focused_diff().row_count() > 0), "the other worktree, on Shelves too")
	_note("the other worktree's shelf")
	other.open_in_files("linked.gd")
	expect(await wait_until(func() -> bool:
		return other.files_view().panel().shown_path() == "linked.gd" and other.files_view().panel().view().row_count() > 0),
			"its file")
	_note("the other worktree's file")
	# Closed on the way: Back opens them again.
	_view.close_compare()
	_view.close_search()
	_view.close_files()

	for i: int in range(_walked.size() - 2, -1, -1):
		_go(&"nav.back")
		await _expect_place(i, "Back")
	for i: int in range(1, _walked.size()):
		_go(&"nav.forward")
		await _expect_place(i, "Forward")
	expect(not Actions.is_enabled(&"nav.forward"), "the last place")
	_page.show_worktree(_view.worktree_path())


## In All files mode Back brings the caret's line of its card back.
func _check_cards() -> void:
	Actions.run_action(&"history.all_files")
	_view.show_in_history(_head, true, "lib.gd")
	var details: CommitDetails = _view.history().details()
	expect(await wait_until(func() -> bool:
		return details.all_files() and details.commit_oid() == _head and details.stream().file_of_path("lib.gd") >= 0),
			"HEAD's files as cards")
	_view.show_diff_line(HISTORY, "lib.gd", 3, false)
	expect(await wait_until(func() -> bool: return String(_spot()["key"]).ends_with("new:3")), "a line of a card")
	var left: Dictionary = _spot()
	_view.show_view(CHANGES)
	_go(&"nav.back")
	expect(await wait_until(func() -> bool:
		return _view.places.has_settled() and _spot() == left, 8000), "Back returns to it: %s, not %s" % [_spot(), left])
	Actions.run_action(&"history.all_files")


## Alt+Left while the keys type in a diff, in a text field, on the search's
## results, and the mouse's side buttons.
func _check_keys() -> void:
	_view.show_view(HISTORY)
	_view.show_view(CHANGES)
	var diff: DiffView = await _changed("app.gd", "helper()")
	_session.draft_begin("changes")
	expect(await wait_until(func() -> bool: return bool(_session.draft_status().get("ready", false))), "app.gd is read")
	diff.editor.place(Vector2i(_row_of(diff, "helper()"), 2))
	diff.grab_focus()
	expect(diff.is_editing(), "a caret in the diff")
	press("Alt+Left")
	expect_eq(_view.view, HISTORY, "Alt+Left goes back from it")
	press("Alt+Right")
	expect_eq(_view.view, CHANGES, "and forward")
	_side_button(MOUSE_BUTTON_XBUTTON1)
	expect_eq(_view.view, HISTORY, "the mouse's back button")
	_side_button(MOUSE_BUTTON_XBUTTON2)
	expect_eq(_view.view, CHANGES, "its forward button")
	_view.open_search("helper", {}, PackedStringArray())
	expect(await wait_until(func() -> bool: return not _view.search().selected_match().is_empty()), "a search")
	_view.search().results().grab_focus()
	press("Alt+Left")
	expect_eq(_view.view, CHANGES, "Alt+Left on the results")
	press("Alt+Right")
	_view.search().focus_field()
	press("Alt+Left")
	expect_eq(_view.view, SEARCH if OS.has_feature("macos") else CHANGES, "in the field, where it moves no caret")


## Unsaved typing asks; Cancel stays with the list as it was.
func _check_unsaved() -> void:
	_view.show_view(HISTORY)
	_view.show_view(CHANGES)
	var diff: DiffView = await _changed("app.gd", "helper()")
	_session.draft_begin("changes")
	expect(await wait_until(func() -> bool: return bool(_session.draft_status().get("ready", false))), "app.gd is read")
	diff.editor.place(Vector2i(_row_of(diff, "helper()"), 0))
	diff.grab_focus()
	type_text("x")
	var unsaved: UnsavedEdits = _view.changes().unsaved()
	expect(await wait_until(func() -> bool: return unsaved.is_dirty()), "typed, unsaved")
	press("Alt+Left")
	expect(unsaved.open_dialog() != null, "Back asks")
	unsaved.answer("cancel")
	expect_eq(_view.view, CHANGES, "Cancel stays")
	expect(not Actions.is_enabled(&"nav.forward"), "with nothing ahead")
	press("Alt+Left")
	unsaved.answer("discard")
	expect(await wait_until(func() -> bool: return _view.view == HISTORY), "Discard goes back")
	expect(Actions.is_enabled(&"nav.forward"), "Changes is ahead")


## A worktree deleted since is passed over.
func _check_gone(repo: String, linked: String) -> void:
	_view.show_view(HISTORY)
	_page.show_worktree(linked)
	expect(await wait_until(func() -> bool: return _page.session.is_ready()), "the other worktree")
	_page.show_worktree(repo)
	expect_eq(String(_page._next_place(false).get("worktree", "")), _page.view_for(linked).worktree_path(),
			"Back leads to it")
	_page.close_worktree(linked)
	_git(repo, ["worktree", "remove", "--force", linked])
	_session.refresh()
	expect(await wait_until(func() -> bool: return _page.worktrees().size() == 1), "it is deleted")
	expect_eq(String(_page._next_place(false).get("worktree", "")), _view.worktree_path(), "Back passes over it")


func _note(place: String) -> void:
	_walked.append([place, _spot()])


func _spot() -> Dictionary:
	return _page.active_view().places.spot()


func _expect_place(index: int, way: String) -> void:
	var expected: Dictionary = _walked[index][1]
	var settled: bool = await wait_until(func() -> bool:
		return _page.active_view().places.has_settled() and _spot() == expected, 8000)
	expect(settled, "%s to %s: %s, not %s" % [way, _walked[index][0], _spot(), expected])


func _go(id: StringName) -> void:
	expect(Actions.run_action(id), "%s has somewhere to go" % id)


## Selects changed file `path` and waits for its diff to have `text`.
func _changed(path: String, text: String) -> DiffView:
	_view.changes().reveal_path(path)
	var diff: DiffView = _view.changes().diff_view()
	expect(await wait_until(func() -> bool:
		return DiffPanel.of(diff).shown_path() == path and _row_of(diff, text) >= 0), "%s's diff" % path)
	return diff


func _in_files(path: String, line: int = 0) -> bool:
	var panel: DiffPanel = _view.files_view().panel()
	return await wait_until(func() -> bool:
		return _view.files_view().current_path() == path and panel.shown_path() == path \
				and String(panel.diff_info().get("state", "")) == "ready" and panel.view().row_count() > 0 \
				and (line == 0 or panel.view().cursor == line - 1))


func _click(on: Control, at: Vector2, ctrl: bool = false) -> void:
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.ctrl_pressed = ctrl
		event.position = at
		on._gui_input(event)


func _side_button(index: MouseButton) -> void:
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = index
		event.pressed = pressed
		event.position = Vector2(300.0, 300.0)
		get_viewport().push_input(event)


func _row_of(diff: DiffView, text: String) -> int:
	for row: int in diff.row_count():
		if diff.line_text(row).contains(text):
			return row
	return -1


func _build_repo(repo: String, linked: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Smoke"])
	_git(repo, ["config", "user.email", "smoke@example.com"])
	var body: String = "extends Node\n\nfunc helper() -> void:\n\tdeeper()\n"
	for i: int in 60:
		body += "\n\nfunc line_%d() -> void:\n\tpass\n" % i
	write_file(repo.path_join("app.gd"), "extends Node\n\nfunc a() -> void:\n\tpass\n")
	write_file(repo.path_join("lib.gd"), body)
	write_file(repo.path_join("util.gd"), "extends Node\n\nfunc deeper() -> void:\n\tpass\n")
	_git(repo, ["add", "-A"])
	_git(repo, ["commit", "-q", "-m", "Start"])
	_first = _git(repo, ["rev-parse", "HEAD"])
	write_file(repo.path_join("lib.gd"), "## Helpers.\n" + body.replace("extends Node\n\n", "extends Node\n"))
	write_file(repo.path_join("app.gd"), "extends Node\n\nfunc a() -> void:\n\thelper()\n")
	_git(repo, ["commit", "-q", "-a", "-m", "Call the helper"])
	_head = _git(repo, ["rev-parse", "HEAD"])
	write_file(repo.path_join("util.gd"), "extends Node\n\nfunc deeper() -> void:\n\tprint()\n")
	_git(repo, ["stash", "-q"])
	write_file(repo.path_join("app.gd"), "extends Node\n\nfunc a() -> void:\n\thelper()\n\tlast()\n")
	_git(repo, ["worktree", "add", "-q", "-b", "linked", linked])
	write_file(linked.path_join("linked.gd"), "extends Node\n")


func _git(repo: String, args: Array) -> String:
	var output: Array = []
	var all: PackedStringArray = PackedStringArray(["-C", repo])
	all.append_array(PackedStringArray(args))
	expect(OS.execute("git", all, output, true) == 0, "git %s: %s" % [" ".join(PackedStringArray(args)), output])
	return String(output[0]).strip_edges() if not output.is_empty() else ""
