extends SmokeTest
## What a launch asks the open window to do (docs/COMMAND.md): each kind of
## request opens its tab and view, one that arrives while a dialog is open
## waits for it, and the window is told to come forward each time. Reads the
## fixtures repo-1 and repo-2 (`-- --fixtures=<dir>`).

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _main: Main = null
var _forward: int = 0


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("open_requests_smoke: no --fixtures, skipped")
		return
	var first: String = fixtures.path_join("repo-1")
	var second: String = fixtures.path_join("repo-2")
	expect_eq(Core.take_open_requests().size(), 0, "a test run was asked nothing")
	expect(not Core.is_shut_out(), "and runs beside the app")
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	var requests: OpenRequests = _main.open_requests()
	requests.come_forward = func() -> void: _forward += 1

	_ask([{"kind": "focus"}])
	await get_tree().process_frame
	expect_eq([_forward, _main.tab_count()], [1, 0], "a launch without a path only brings the window up")

	_ask([{"kind": "repo", "repo": first}])
	expect(await wait_until(func() -> bool: return _main.page_for(first) != null), "a repository opens")
	_ask([{"kind": "file", "repo": second, "file": "README.md", "line": 1}])
	expect(await wait_until(func() -> bool:
		return _main.current_page() == _main.page_for(second) and _shows(WorktreeView.View.FILES)),
			"a file opens its repository on Files")
	expect(await wait_until(func() -> bool:
		return _view().files_view().current_path() == "README.md"), "at the file")
	_ask([{"kind": "repo", "repo": first}])
	expect(await wait_until(func() -> bool: return _main.current_page() == _main.page_for(first)),
			"an open repository's tab is shown again")
	expect_eq(_main.tab_count(), 2, "not opened twice")

	_ask([{"kind": "blame", "repo": first, "file": "README.md", "line": 1}])
	expect(await wait_until(func() -> bool: return _shows(WorktreeView.View.FILE)), "a blame opens File history")
	expect_eq(_view().file_view().shown_path(), "README.md", "on the file")
	_view().show_view(WorktreeView.View.CHANGES)
	_ask([{"kind": "history", "repo": first, "file": "app.txt"}])
	expect(await wait_until(func() -> bool:
		return _shows(WorktreeView.View.FILE) and _view().file_view().shown_path() == "app.txt"),
			"a history too")

	# A dialog keeps the views as they are until it closes.
	Actions.run_action(&"app.about")
	expect(requests.is_blocked(), "a dialog is open")
	_forward = 0
	_ask([{"kind": "compare", "repo": first, "left": "HEAD~1", "right": "HEAD", "mode": "exact"}])
	for i: int in 5:
		await get_tree().process_frame
	expect_eq([_forward, _view().view], [1, WorktreeView.View.FILE], "the window comes up, the comparison waits")
	_main.about_dialog().hide()
	expect(await wait_until(func() -> bool: return _shows(WorktreeView.View.COMPARE)), "and opens once it closes")
	expect_eq(_view().compare().shown_request(),
			{"left": "HEAD~1", "right": "HEAD", "working": false, "mode": "exact"}, "as asked")

	while _main.tab_count() > 0:
		_main.close_tab(0)
	_main.queue_free()
	await get_tree().process_frame


func _ask(asked: Array[Dictionary]) -> void:
	_main.open_requests().add(asked)


func _view() -> WorktreeView:
	return _main.current_page().active_view()


func _shows(view: WorktreeView.View) -> bool:
	return _main.current_page() != null and _view() != null and _view().view == view
