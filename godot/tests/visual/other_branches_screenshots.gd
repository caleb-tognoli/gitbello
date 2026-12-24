extends Node
## History's icon on the commits the current branch lacks, and what an empty
## search says, in numbered shots, dark then light, most with a 2x crop: the
## rows (a branch of its own, stacked branches with their count, a branch and
## its remote copy, a remote-only branch, a tag alone, beside the commits to
## push), the popover a click opens, the menu a right-click opens, a search
## dimming rows, compact rows, the minimum window width, then with Show on
## Matches "No matches", an `on:` naming nothing (short and long), "On another
## branch", the same `on:` with Show on All, and a search whose git failed
## before and after git works again. Each shot prints the rows with their
## count and tooltip, the field's count and the empty list's text and buttons.
## Builds its repository in `<work>` (throwaway); it saves the row and Show
## settings and breaks the global git config for a moment: launch with
## `GITBELLO_CONFIG` and `GIT_CONFIG_GLOBAL` set to scratch files (it quits
## without them). On a build without the icon its shots are left out.
##
##   --work=<empty dir> --out=<dir>

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const LONG_NAME: String = "feature/a-very-long-branch-name-that-was-deleted-after-its-merge-last-month"

var _out: String = ""
var _step: int = 0
var _hour: int = 0
var _history: HistoryView = null
var _list: CommitList = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	var config: String = OS.get_environment("GIT_CONFIG_GLOBAL")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty() or config.is_empty():
		printerr("other_branches_screenshots: pass --work=<empty dir> --out=<dir> with GITBELLO_CONFIG and GIT_CONFIG_GLOBAL set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = work.path_join("branches")
	_build_repo(work, repo)
	get_window().gui_embed_subwindows = true
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	Core.set_history_only_matches(false)
	var page: RepoTab = main.open_repo(repo)
	page.show_view(WorktreeView.View.HISTORY)
	_history = page.history()
	_list = _history.commit_list()
	if not await _wait(func() -> bool: return _list.row_count() > 0 and page.session.is_ready()):
		return
	Actions.run_action(&"history.detailed_rows")
	Actions.run_action(&"history.all_branches")
	if not await _wait(func() -> bool: return _list.row_count() == 12):
		return
	var has_icon: bool = _list.has_method(&"others_rect")
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		await _settle()
		await _shot("%s-all-branches" % mode)
		if has_icon:
			var stacked: int = _row("Add the parser")
			_click(stacked, MOUSE_BUTTON_LEFT)
			await _shot("%s-click-lists-branches" % mode)
			_history.refs_popover().hide()
			_click(_row("Remember the last user"), MOUSE_BUTTON_RIGHT)
			await _shot("%s-right-click-one-branch" % mode)
			page.close_menu()
		_history.search_field().set_text("parser")
		if not await _wait(func() -> bool: return _history.status_text().contains("2")):
			return
		await _shot("%s-search-dims-rows" % mode)
		_history.search_field().set_text("")
		Actions.run_action(&"history.compact_rows")
		await _shot("%s-compact-rows" % mode)
		var size: Vector2i = get_window().size
		get_window().size = get_window().min_size
		await _shot("%s-compact-narrow" % mode)
		Actions.run_action(&"history.detailed_rows")
		await _shot("%s-detailed-narrow" % mode)
		get_window().size = size
		await _empty_shots(mode)
	await _failed_search(page, config)
	get_tree().quit(0)


## What the empty list says with Show on Matches, then the field with All.
func _empty_shots(mode: String) -> void:
	Actions.run_action(&"history.show_matches")
	await _search("no such words")
	await _shot("%s-no-matches" % mode)
	await _search("on:foo")
	await _shot("%s-unknown-branch" % mode)
	await _search("on:" + LONG_NAME)
	await _shot("%s-unknown-long-name" % mode)
	Actions.run_action(&"history.show_all")
	await _search("on:" + LONG_NAME)
	await _shot("%s-unknown-show-all" % mode)
	Actions.run_action(&"history.show_matches")
	Actions.run_action(&"history.current_branch")
	await _search("origin/hotfix")
	await _shot("%s-on-another-branch" % mode)
	_clear()
	Actions.run_action(&"history.show_all")
	Actions.run_action(&"history.all_branches")
	await _wait(func() -> bool: return _list.row_count() == 12)


## A search while git's global config can't be read, then once it can.
func _failed_search(page: RepoTab, config: String) -> void:
	var before: String = FileAccess.get_file_as_string(config)
	_write(config, "[broken\n")
	await _search("on:main")
	await _shot("light-search-failed")
	_write(config, before)
	page.session.refresh()
	for second: int in 5:
		await get_tree().create_timer(1.0).timeout
	await _shot("light-search-after-git-works")
	_clear()


## Escape clears the text, then the chips.
func _clear() -> void:
	_history.search_field().focus_text()
	for press: int in 2:
		var event: InputEventKey = InputEventKey.new()
		event.keycode = KEY_ESCAPE
		event.pressed = true
		get_viewport().push_input(event)
	_list.grab_focus()


func _search(text: String) -> void:
	_clear()
	_history.search_field().set_text(text)
	await _wait(func() -> bool:
		var info: Dictionary = _history.session.search_info()
		return bool(info.get("done", false)) and not bool(info.get("pending", false)) and not _history.session.graph_reloading())
	_list.grab_focus()


func _row(subject: String) -> int:
	for row: int in _list.row_count():
		if String(_list.row_data(row).get("subject", "")) == subject:
			return row
	return -1


## Clicks the icon of `row` with `button`.
func _click(row: int, button: MouseButton) -> void:
	var area: Rect2 = _list.call(&"others_rect", row)
	var at: Vector2 = _list.get_global_transform() * area.get_center()
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = button
		event.position = at
		event.global_position = at
		event.pressed = pressed
		get_viewport().push_input(event)


func _shot(shot_name: String) -> void:
	await _settle()
	var image: Image = get_viewport().get_texture().get_image()
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, shot_name])
	image.save_png(path)
	var area: Rect2 = _history.left_pane().get_global_rect()
	area.size.x += 220.0  # The popover and the menu reach past the list.
	area.size.y = minf(area.size.y, 640.0)
	_crop(image, area, 2, "%02d-%s-2x.png" % [_step, shot_name])
	print("SHOT %s count='%s' (tooltip '%s') empty='%s'" % [path, _history.status_text(),
			_history.search_field().count_label().tooltip_text, _history.empty_text()])
	for child: Node in _list.find_children("*", "EmptyState", true, false):
		if (child as EmptyState).visible:
			print("  buttons: ", ", ".join((child as EmptyState).button_labels()))
	if not _list.has_method(&"others_rect"):
		return
	for row: int in _list.row_count():
		var icon: Rect2 = _list.call(&"others_rect", row)
		if icon.has_area():
			print("  %-28s %d  %s" % [_list.row_data(row)["subject"], int(_list.row_data(row)["other_refs"]),
					_list._get_tooltip(icon.get_center()).replace("\n", " / ")])


func _crop(image: Image, area: Rect2, scale: int, file_name: String) -> void:
	var rect: Rect2i = Rect2i(area).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if rect.size.x <= 0 or rect.size.y <= 0:
		return
	var crop: Image = image.get_region(rect)
	crop.resize(rect.size.x * scale, rect.size.y * scale, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(file_name))


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("other_branches_screenshots: timed out after shot %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _settle() -> void:
	for frame: int in 30:
		await get_tree().process_frame


## Twelve commits: two on main with one more to push; `feature/login` pushed
## with a commit more; `stack/api` and `stack/ui` on `stack/parser`;
## `origin/hotfix` only on the remote; tag `v0.9-rc1` on a deleted branch.
func _build_repo(work: String, repo: String) -> void:
	var remote: String = work.path_join("remote.git")
	DirAccess.make_dir_recursive_absolute(remote)
	_git(remote, ["init", "-q", "--bare", "-b", "main"])
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["remote", "add", "origin", remote])
	_commit(repo, "readme.md", "Start the project")
	_commit(repo, "app.txt", "Add the window")
	_git(repo, ["checkout", "-q", "-b", "stack/parser"])
	_commit(repo, "parser.txt", "Add the parser")
	_git(repo, ["checkout", "-q", "-b", "stack/api"])
	_commit(repo, "api.txt", "Expose the parser's API")
	_git(repo, ["checkout", "-q", "-b", "stack/ui"])
	_commit(repo, "ui.txt", "Show errors in the editor")
	_git(repo, ["checkout", "-q", "-b", "candidate", "main"])
	_commit(repo, "candidate.txt", "Prepare the first candidate")
	_git(repo, ["tag", "v0.9-rc1"])
	_git(repo, ["checkout", "-q", "-b", "hotfix", "main"])
	_commit(repo, "hotfix.txt", "Fix a crash on launch")
	_git(repo, ["push", "-q", "origin", "hotfix", "main"])
	_git(repo, ["checkout", "-q", "-b", "feature/login", "main"])
	_commit(repo, "login.txt", "Add the login form")
	_git(repo, ["push", "-q", "-u", "origin", "feature/login"])
	_commit(repo, "login.txt", "Remember the last user")
	_git(repo, ["checkout", "-q", "main"])
	_git(repo, ["branch", "-q", "-D", "candidate", "hotfix"])
	_git(repo, ["branch", "-q", "-u", "origin/main"])
	_commit(repo, "app.txt", "Resize the window")
	_commit(repo, "app.txt", "Remember where the window was")
	_git(repo, ["push", "-q", "origin", "main"])
	_commit(repo, "app.txt", "Open the window centred")


func _commit(repo: String, file: String, message: String) -> void:
	_hour += 1
	_write(repo.path_join(file), "%s\n" % message)
	_git(repo, ["add", "."])
	var date: String = "2026-03-%02dT%02d:00:00+00:00" % [1 + floori(_hour / 24.0), _hour % 24]
	OS.set_environment("GIT_AUTHOR_DATE", date)
	OS.set_environment("GIT_COMMITTER_DATE", date)
	_git(repo, ["-c", "user.name=Ada Lovelace", "-c", "user.email=ada@example.com", "commit", "-q", "-m", message])


func _write(path: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
