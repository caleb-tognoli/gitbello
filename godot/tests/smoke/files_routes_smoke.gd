extends SmokeTest
## The ways into the Files view (docs/FILES_VIEW.md): Open in Files from
## Changes, History, Compare, File history, Search and Definitions, each with
## its version and line; Ctrl+Shift+E without a file and in Files; the
## question about a deleted file; the question before the version switches
## (asked, skipped, cancelled) and the one about unsaved edits after it; a
## Markdown file opened at a line; and Ctrl+W, Ctrl+Tab and Ctrl+Shift+Tab on
## the file tabs. Builds its own repository. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const CHANGES: WorktreeView.View = WorktreeView.View.CHANGES
const HISTORY: WorktreeView.View = WorktreeView.View.HISTORY
const SHELVES: WorktreeView.View = WorktreeView.View.SHELVES
const COMPARE: WorktreeView.View = WorktreeView.View.COMPARE
const FILE: WorktreeView.View = WorktreeView.View.FILE
const SEARCH: WorktreeView.View = WorktreeView.View.SEARCH
const FILES: WorktreeView.View = WorktreeView.View.FILES
const KEY: String = "Ctrl+Shift+E"

var _view: WorktreeView = null
var _files: FilesView = null
var _session: RepoSession = null
var _first: String = ""
var _head: String = ""


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("files_routes_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("files-routes")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	_view = main.open_repo(repo).active_view()
	_session = _view.session
	_files = _view.files_view()
	expect(await wait_until(func() -> bool:
		return _session.is_ready() and _session.change_index("app.gd") >= 0), "the repository loads")

	_check_menus()
	await _check_changes()
	await _check_history()
	await _check_question()
	await _check_compare()
	await _check_file_history()
	await _check_search(repo)
	await _check_definitions()
	await _check_unsaved(repo)
	await _check_markdown()
	_check_keys(main, repo)
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## In every file's menu; under Copy and Find definition, above Open in ▸, in
## a text's.
func _check_menus() -> void:
	for ids: Array in [Menus.changed_file(&""), Menus.file_at_commit(), Menus.search_match(), Menus.file_history_file(),
			Menus.folder(), FileView.VERSION_MENU_ACTIONS]:
		expect(&"files.open" in ids, "in a file's and a folder's menu")
	expect(&"definition.open_in_files" in Menus.definition_row(""), "and in a definition's")
	for ids: Array in [Menus.diff(), Menus.search_preview(), FileView.BLAME_MENU_ACTIONS]:
		expect(ids.find(&"files.open") > ids.find(&"definition.uses"), "a text's menu has it after Find uses")


## The working copy's file: from the list where its tab was, from the diff at
## the caret's line, a removed line's neighbour; a deleted one asked about; the
## key without a file.
func _check_changes() -> void:
	_view.show_view(SHELVES)
	press(KEY)
	expect_eq([_view.view, _files.current_path()], [FILES, ""], "without a file the key shows Files")
	_view.show_view(CHANGES)
	_view.changes().reveal_path("old.gd")
	press(KEY)
	expect(await _asked(), "a deleted file is asked about")
	expect_eq([_view.view, _view.version_question().title], [CHANGES, tr("Deleted file")], "with the view left as it is")
	expect(_view.version_question().question_text().contains("Fix the login loop"),
			"naming the last commit with it: %s" % _view.version_question().question_text())
	_cancel(_view.version_question())
	expect_eq([_view.view, _files.tabs().shown_tabs().size()], [CHANGES, 0], "Cancel changes nothing")
	_view.changes().reveal_path("app.gd")
	var diff: DiffView = _view.changes().diff_view()
	expect(await wait_until(func() -> bool: return _row_of(diff, "removed()") >= 0), "app.gd's diff loads")
	_view.changes().list().grab_focus()
	press(KEY)
	expect_eq(_view.view, FILES, "Ctrl+Shift+E opens Files")
	expect(await _shows("app.gd"), "on the file")
	expect(_files.list().has_focus(), "the tree has the keys")
	press("Escape")
	press(KEY)
	expect_eq(_view.view, FILES, "in Files the key stays there")
	_view.show_view(CHANGES)
	diff.grab_focus()
	diff.select_only(_row_of(diff, "removed()"))
	expect(Actions.run_action(&"files.open"), "Open in Files from the diff")
	expect(await _on_line("app.gd", 6), "a removed line opens on the next one: %d" % _files.panel().view().cursor)
	expect(_files.panel().view().has_focus(), "with the keys in the text")


## A commit's file, HEAD's too, is that commit's.
func _check_history() -> void:
	_files.close()
	_view.show_in_history(_head, true, "app.gd")
	var details: CommitDetails = _view.history().details()
	expect(await wait_until(func() -> bool:
		return details.commit_oid() == _head and details.shown_file() == "app.gd"), "HEAD shows its app.gd")
	expect(Actions.run_action(&"files.open"), "it opens in Files")
	expect(await _shows("app.gd"), "the file")
	expect_eq(_files.version(), _head, "as the commit has it")
	_view.show_in_history(_head, true, "gone.txt")
	expect(await wait_until(func() -> bool: return details.shown_file() == "gone.txt"), "the file it deleted")
	Actions.run_action(&"files.open")
	expect(await _asked(), "is asked about")
	expect(_view.version_question().question_text().contains("Start"), "with the commit before it: %s"
			% _view.version_question().question_text())
	_view.version_question().submit()
	expect(await _shows("gone.txt"), "Open that version shows it")
	expect_eq(_files.version(), _first, "in the last commit with it")
	_view.show_in_history(_head, true, "gone.txt")
	expect(await wait_until(func() -> bool: return details.shown_file() == "gone.txt"), "the deleted file again")
	Actions.run_action(&"files.open")
	expect(await wait_until(func() -> bool: return _view.view == FILES), "with Files where it is, it opens")
	expect(_view.version_question() == null and _files.version() == _first, "without a question")
	_files.close()
	_view.show_in_history(_head, true, "app.gd")
	expect(await wait_until(func() -> bool: return details.shown_file() == "app.gd"), "HEAD's app.gd again")
	Actions.run_action(&"files.open")


## With tabs open in another version it asks; the same version is not asked.
func _check_question() -> void:
	expect(await _shows("app.gd"), "a tab of HEAD's commit is open")
	_view.show_view(CHANGES)
	_view.changes().reveal_path("notes.md")
	Actions.run_action(&"files.open")
	expect(await _asked(), "going to the working copy asks")
	var question: FormDialog = _view.version_question()
	if question == null:
		return
	expect_eq(question.title, tr("Switch version in Files"), "what it does")
	expect(question.question_text().contains("Fix the login loop") and question.question_text().contains("Working copy") \
			and question.question_text().contains("1 tab"), "from where to where: %s" % question.question_text())
	_cancel(question)
	expect_eq(_view.view, CHANGES, "Cancel stays")
	expect_eq([_files.version(), _files.tabs().shown_tabs().size()], [_head, 1], "and changes nothing")
	expect(_view.files_button().button_pressed == false and _view.view_tab(CHANGES).button.button_pressed, "nor the switch")
	Actions.run_action(&"files.open")
	expect(await _asked(), "asked again")
	expect(_view.version_question().alternative_button().visible, "HEAD has the file: it can open there")
	_view.version_question().alternative_button().pressed.emit()
	expect(await _shows("notes.md"), "Open in the open version")
	expect_eq(_files.version(), _head, "leaves the version")
	_view.show_view(CHANGES)
	Actions.run_action(&"files.open")
	expect(await _asked(), "and once more")
	_view.version_question().submit()
	expect_eq(_view.view, FILES, "Switch opens Files")
	expect(await _shows("notes.md"), "on the file")
	expect(_files.is_working(), "in the working copy")
	_view.show_view(CHANGES)
	_view.changes().reveal_path("app.gd")
	Actions.run_action(&"files.open")
	expect(_view.version_question() == null and _view.view == FILES, "the same version is not asked about")
	# The commit a shown branch is at: Files stays on the branch.
	_files.set_version("refs/heads/main")
	expect(await wait_until(func() -> bool: return _files.version() == "refs/heads/main"), "Files shows main")
	_view.show_in_history(_head, true, "app.gd")
	expect(await wait_until(func() -> bool: return _view.history().details().shown_file() == "app.gd"), "HEAD's app.gd")
	Actions.run_action(&"files.open")
	expect(_view.version_question() == null, "main's own commit is not asked about")
	expect(await _shows("app.gd"), "its file shows")
	expect_eq(_files.version(), "refs/heads/main", "on main")


## Compare's right side, a branch as the branch.
func _check_compare() -> void:
	_files.close()
	_view.open_compare(_first, "topic", false)
	var compare: CompareView = _view.compare()
	expect(await wait_until(func() -> bool: return compare.shown_file() == "topic.txt"), "topic's file is selected")
	expect(Actions.run_action(&"files.open"), "it opens")
	expect(await _shows("topic.txt"), "in Files")
	expect_eq(_files.version(), "refs/heads/topic", "on topic")


## The version shown, at the blame's line.
func _check_file_history() -> void:
	_files.close()
	_view.open_file_history("app.gd", "", "", 1)
	var history: FileView = _view.file_view()
	expect(await wait_until(func() -> bool:
		var row: int = history.version_list().row_of(_first)
		return row >= 0 and history.version_list().row_count() > row and history.blame_view().row_count() > 0),
			"app.gd's history")
	history.version_list().select_only(history.version_list().row_of(_first))
	expect(await wait_until(func() -> bool:
		return history.blame_view().visible and history.blame_view().row_count() > 2 \
				and history.shown_version() == _first), "its first version's blame")
	history.blame_view().grab_focus()
	history.go_to_line(2)
	expect(Actions.run_action(&"files.open"), "it opens")
	expect(await _on_line("app.gd", 3), "on the blame's line")
	expect_eq(_files.version(), _first, "in that version")


## Enter on a match, in the version searched; Enter on a name.
func _check_search(repo: String) -> void:
	_files.close()
	write_file(repo.path_join("typed.txt"), "one\ntwo\nneedle\n")
	_session.refresh()
	_view.open_search("needle", {}, PackedStringArray())
	var search: SearchView = _view.search()
	expect(await wait_until(func() -> bool:
		return String(search.selected_match().get("path", "")) == "typed.txt"), "the match is selected")
	search.results().line_activated.emit(int(_session.repo_search_info()["selected"]), 3)
	expect_eq(_view.view, FILES, "Enter opens Files")
	expect(await _on_line("typed.txt", 3), "on the match's line")
	_view.open_search("removed", {"oid": _head, "subject": "Fix the login loop"}, PackedStringArray())
	expect(await wait_until(func() -> bool:
		return search.searched_rev() == _head and String(search.selected_match().get("path", "")) == "app.gd"),
			"HEAD's match")
	expect_eq(String(_view.files_target().get("spec", "")), _head, "opens as the commit has it")
	Actions.run_action(&"files.open")
	expect(await _asked(), "asking first")
	_cancel(_view.version_question())


## A definition's file, from its row.
func _check_definitions() -> void:
	_files.close()
	_view.show_view(CHANGES)
	_view.changes().reveal_path("app.gd")
	_view.find_definition({"name": "helper", "path": "app.gd", "source": "", "line": 3, "column": 1})
	expect(await wait_until(func() -> bool: return not _view.definition_row().is_empty()), "a definition is found")
	expect(Actions.run_action(&"definition.open_in_files"), "it opens")
	expect(await _on_line("lib.gd", 3), "on its line")


## Unsaved typing asks after the version; Cancel on either leaves all as it
## was. History's unsaved message asks too.
func _check_unsaved(repo: String) -> void:
	_files.close()
	_view.open_in_files("lib.gd", _head)
	expect(await _shows("lib.gd"), "a tab of a commit")
	_view.show_view(CHANGES)
	_view.changes().reveal_path("notes.md")
	var unsaved: UnsavedEdits = _view.changes().unsaved()
	await _type(_view.changes().diff_view(), "changes", "draft ")
	Actions.run_action(&"files.open")
	expect(await _asked() and unsaved.open_dialog() == null, "the version first")
	_view.version_question().submit()
	expect(unsaved.open_dialog() != null, "then the typing")
	unsaved.answer("cancel")
	expect_eq([_view.view, _files.version()], [CHANGES, _head], "Cancel leaves both as they were")
	expect(unsaved.is_dirty(), "the typing too")
	Actions.run_action(&"files.open")
	expect(await _asked(), "asked again")
	_view.version_question().submit()
	unsaved.answer("ok")
	expect(await wait_until(func() -> bool: return _view.view == FILES), "Save goes on")
	expect(await _shows("notes.md"), "to the file")
	expect(read_file(repo.path_join("notes.md")).contains("draft "), "saved")

	# In Search's preview: Cancel keeps the switch as it was, Files closed.
	_files.close()
	_view.open_search("needle", {}, PackedStringArray())
	expect(await wait_until(func() -> bool:
		var previewed: Dictionary = _session.repo_search_preview_info()
		return String(previewed.get("path", "")) == "typed.txt" and String(previewed.get("state", "")) == "text"),
			"typed.txt is previewed")
	await _type(_view.search().preview(), "search", "more ")
	_view.search().results().line_activated.emit(int(_session.repo_search_info()["selected"]), 3)
	expect(unsaved.open_dialog() != null, "Search's typing asks")
	unsaved.answer("cancel")
	expect_eq(_view.view, SEARCH, "Cancel stays in Search")
	expect(not _view.files_button().visible, "without a Files button")
	unsaved.discard()

	# History's message.
	_view.show_in_history(_head, true, "app.gd")
	var header: CommitHeader = _view.history().details().header()
	expect(await wait_until(func() -> bool: return header.commit_oid() == _head and header.can_edit() \
			and _view.history().details().shown_file() == "app.gd"), "HEAD can be reworded")
	Actions.run_action(&"commit.reword_inline")
	header.summary_edit().text = "Another summary"
	expect(_view.history().reword_dirty(), "an unsaved message")
	Actions.run_action(&"files.open")
	var leave: FormDialog = _view.history()._leave
	expect(leave.visible, "asks before Files")
	_cancel(leave)
	expect(_view.view == HISTORY and not _view.files_button().visible, "Cancel stays in History")
	header.end_edit()


## A Markdown file opened at a line shows its text there; the saved mode
## stays Preview.
func _check_markdown() -> void:
	Core.set_diff_mode("markdown", "preview")
	_view.open_in_files("notes.md", "", 3)
	expect(await _on_line("notes.md", 3), "the text at the line")
	expect(not _files.panel().showing_preview(), "not the preview")
	expect_eq(Core.diff_mode("markdown"), "preview", "Preview stays the saved mode")
	_files.panel().choose_mode("preview")
	expect(_files.panel().showing_preview(), "choosing Preview shows it")
	_files.open_file("app.gd", false)
	expect(await _shows("app.gd"), "another file")
	_files.open_file("notes.md", false)
	expect(await _shows("notes.md") and _files.panel().showing_preview(), "and it stays")


## Ctrl+W, Ctrl+Tab and Ctrl+Shift+Tab: the file tabs while one is open, else
## the repositories'.
func _check_keys(main: Main, repo: String) -> void:
	_view.show_view(FILES)
	_files.close_tabs("all")
	_files.open_file("app.gd", true)
	var tabs: int = main.tab_count()
	var current: int = main.tab_bar().current_tab
	press("Ctrl+Tab")
	expect_eq([_files.current_path(), main.tab_bar().current_tab], ["app.gd", current],
			"with one file open Ctrl+Tab does nothing")
	_files.open_file("lib.gd", true)
	press("Ctrl+Tab")
	expect_eq(_files.current_path(), "app.gd", "Ctrl+Tab goes round the files")
	press("Ctrl+Shift+Tab")
	expect_eq(_files.current_path(), "lib.gd", "Ctrl+Shift+Tab back")
	press("Ctrl+W")
	expect_eq([_files.current_path(), main.tab_count()], ["app.gd", tabs], "Ctrl+W closes the file")
	# One of a pair rebound: the other keeps its key.
	Actions.set_shortcut(&"files.close_tab", "Ctrl+Alt+F8")
	expect_eq(Actions.action_for_event(Shortcuts.parse("Ctrl+W")), &"tab.close", "rebound, Ctrl+W is the tab's")
	Actions.set_shortcut(&"files.close_tab", "")
	expect(Actions.conflicts(&"files.close_tab", "Ctrl+W").is_empty() \
			and Actions.conflicts(&"tab.close", "Ctrl+W").is_empty(), "the pair does not clash")
	expect_eq(Actions.conflicts(&"app.about", "Ctrl+W").size(), 2, "a third one clashes with both")
	# Rebound, Open in Files moves with both its behaviours.
	Actions.set_shortcut(&"files.open", "Ctrl+Alt+F9")
	_view.show_view(HISTORY)
	_view.show_view(SHELVES)
	press("Ctrl+Alt+F9")
	expect_eq(_view.view, FILES, "rebound, the key still shows Files without a file")
	Actions.set_shortcut(&"files.open", "")
	press("Ctrl+W")
	expect(_files.current_path().is_empty(), "the last file closes")
	main.open_repo(repo.get_base_dir().path_join("repo-2"))
	main.tab_bar().current_tab = current
	expect_eq(_view.view, FILES, "Files shows without a file")
	expect_eq(Actions.action_for_event(Shortcuts.parse("Ctrl+Tab")), &"tab.next", "Ctrl+Tab is the repositories'")
	press("Ctrl+W")
	expect_eq(main.tab_count(), tabs, "and Ctrl+W closes the repository's tab")


## Waits until Files asks something.
func _asked() -> bool:
	return await wait_until(func() -> bool: return _view.version_question() != null)


func _cancel(question: FormDialog) -> void:
	question.hide()
	question.canceled.emit()


## Types `text` at the start of the file `diff` shows, unsaved.
func _type(diff: DiffView, slot: String, text: String) -> void:
	expect(await wait_until(func() -> bool: return diff.row_count() > 0 and diff.editor != null), "the text shows")
	_session.draft_begin(slot)
	expect(await wait_until(func() -> bool: return bool(_session.draft_status().get("ready", false))), "its file is read")
	diff.editor.place(Vector2i(0, 0))
	diff.grab_focus()
	type_text(text)
	expect(await wait_until(func() -> bool: return _view.changes().unsaved().is_dirty()), "typed, unsaved")


func _row_of(diff: DiffView, text: String) -> int:
	for row: int in diff.row_count():
		if diff.line_text(row).contains(text):
			return row
	return -1


## Waits until Files has read and shows the file at `path`.
func _shows(path: String) -> bool:
	return await wait_until(func() -> bool:
		return _files.current_path() == path and not String(_files.info()["kind"]).is_empty() \
				and _files.panel().shown_path() == path)


## Waits until Files shows the text of `path` with the caret on `line`.
func _on_line(path: String, line: int) -> bool:
	return await _shows(path) and await wait_until(func() -> bool: return _files.panel().view().cursor == line - 1)


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Smoke"])
	_git(repo, ["config", "user.email", "smoke@example.com"])
	write_file(repo.path_join("app.gd"), "extends Node\n\nfunc a() -> void:\n\thelper()\n")
	write_file(repo.path_join("lib.gd"), "extends Node\n\nfunc helper() -> void:\n\tpass\n")
	write_file(repo.path_join("notes.md"), "# Notes\n\nSome text.\n")
	write_file(repo.path_join("gone.txt"), "gone\n")
	write_file(repo.path_join("old.gd"), "extends Node\n")
	_git(repo, ["add", "-A"])
	_git(repo, ["commit", "-q", "-m", "Start"])
	_first = _git(repo, ["rev-parse", "HEAD"])
	_git(repo, ["checkout", "-q", "-b", "topic"])
	write_file(repo.path_join("topic.txt"), "topic\n")
	_git(repo, ["add", "-A"])
	_git(repo, ["commit", "-q", "-m", "Topic"])
	_git(repo, ["checkout", "-q", "main"])
	write_file(repo.path_join("app.gd"), "extends Node\n\nfunc a() -> void:\n\thelper()\n\tkept()\n\tremoved()\n\tlast()\n")
	DirAccess.remove_absolute(repo.path_join("gone.txt"))
	_git(repo, ["add", "-A"])
	_git(repo, ["commit", "-q", "-m", "Fix the login loop"])
	_head = _git(repo, ["rev-parse", "HEAD"])
	write_file(repo.path_join("app.gd"), "extends Node\n\nfunc a() -> void:\n\thelper()\n\tkept()\n\tlast()\n")
	write_file(repo.path_join("notes.md"), "# Notes\n\nSome text.\n\nMore.\n")
	DirAccess.remove_absolute(repo.path_join("old.gd"))


func _git(repo: String, args: Array) -> String:
	var output: Array = []
	var all: PackedStringArray = PackedStringArray(["-C", repo])
	all.append_array(PackedStringArray(args))
	expect(OS.execute("git", all, output, true) == 0, "git %s: %s" % [" ".join(PackedStringArray(args)), output])
	return String(output[0]).strip_edges() if not output.is_empty() else ""
