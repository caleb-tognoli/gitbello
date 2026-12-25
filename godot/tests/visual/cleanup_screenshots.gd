extends Node
## Repository → Clean up… (docs/CLEANUP.md) in numbered shots, dark then
## light, each of the window with a 2x copy and its lines printed: the
## Repository menu (drawn in), looking, the list, its end, chips turned off
## and on (partial boxes, the keyboard on a chip), the filter, no match, the
## narrowest window, the "Unsaved edits" question about a file typed in a
## clean worktree, the window after its Cancel, the "Local changes" question
## after its Save (that worktree among them, and one in conflict), the toast after Shelve and delete (what was shelved, what was
## kept) with its Details, the list after Undo and "Nothing to clean up".
## Builds a repository with a remote per theme in `--work` and deletes
## branches, worktrees and shelves there: an empty throwaway folder only,
## with `GITBELLO_CONFIG` and `GIT_CONFIG_GLOBAL` set to scratch files (it
## quits without the latter).
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const LONG: String = "feature/login-form-with-remember-me-and-password-reset"

var _main: Main
var _page: RepoTab
var _window: CleanupDialog
var _repo: String = ""
var _out: String = ""
var _suffix: String = ""
var _step: int = 0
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
	if _out.is_empty() or work.is_empty() or OS.get_environment("GIT_CONFIG_GLOBAL").is_empty():
		printerr("cleanup_screenshots: pass --work=<empty dir> --out=<dir>, with GIT_CONFIG_GLOBAL set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 760)
	for theme: String in ["dark", "light"]:
		_suffix = "" if theme == "dark" else "-light"
		_build_repo(work.path_join(theme))
		Actions.run_action(StringName("view.theme_" + theme))
		await _frames(10)
		await _walk()
	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


func _walk() -> void:
	_page = _main.open_repo(_repo)
	var session: RepoSession = _page.session
	await _until(func() -> bool: return session.is_ready() and Actions.is_enabled(&"repo.clean_up"))
	await _type_in(_repo.get_base_dir().path_join("login-form"), LONG.get_file() + ".txt")
	session = _page.session
	_window = _main.cleanup_dialog() as CleanupDialog
	await _shot_menu("repository-menu")
	Actions.run_action(&"repo.clean_up")
	await _shot_window("looking", 25)
	await _listed()
	await _shot_window("list")
	var scroll: ScrollContainer = _window.line_with("# ").get_parent().get_parent() as ScrollContainer
	scroll.scroll_vertical = 100_000
	await _shot_window("list-end")
	scroll.scroll_vertical = 0

	# Keeping a folder keeps its branch; the keyboard on a chip.
	var topic: CleanupLine = _window.line_with(LONG)
	topic.chips()[1].pressed.emit()
	_window.line_with(" changed-colors").chips()[0].pressed.emit()
	await _shot_window("chips")
	topic.box.toggled_to.emit(true)
	_window.line_with(" changed-colors").box.toggled_to.emit(false)
	_window.filter_field().set_text("login")
	_window.filter_field().changed.emit()
	await _shot_window("filter")
	_window.filter_field().set_text("no such thing")
	_window.filter_field().changed.emit()
	await _shot_window("no-match")
	_window.filter_field().set_text("")
	_window.filter_field().changed.emit()
	var size: Vector2i = _window.size
	_window.size = Vector2i(420, 480)
	await _shot_window("narrow")
	_window.size = size

	# Delete asks about unsaved edits, then about local changes.
	_window.line_with(" changed-colors").box.toggled_to.emit(true)
	_window.line_with(" clashing").box.toggled_to.emit(true)
	await _shot_window("changed-on")
	_window.tool_button("delete").pressed.emit()
	var unsaved: UnsavedEdits = _page.changes().unsaved()
	await _shot_form("unsaved-edits", unsaved.open_dialog())
	unsaved.answer("cancel")
	await _shot_window("unsaved-cancelled")
	_window.tool_button("delete").pressed.emit()
	unsaved.answer("ok")
	var question: FormDialog = _page.ops().confirm_dialog()
	await _until(func() -> bool: return question.visible)
	await _shot_form("local-changes", question)
	question.submit()
	await _until(func() -> bool: return _main.toasts().toast_texts().has(tr("Cleaned up")))
	await _frames(30)
	await _shot_app("toast")
	_main.toasts().press_fix("Details", tr("Cleaned up"))
	await _frames(10)
	for child: Node in _main.toasts().get_children():
		var details: ErrorDetails = child as ErrorDetails
		if details != null:
			var form: FormDialog = details.get_child(0) as FormDialog
			await _shot_any("kept-details", form)
			form.hide()
	_main.toasts().close_all()

	Actions.run_action(&"edit.undo")
	await _until(func() -> bool: return session.newest_undo() != "cleanup")
	await _frames(20)
	Actions.run_action(&"repo.clean_up")
	await _listed()
	await _shot_window("after-undo")

	# All of it, then nothing is left.
	for turn: int in 3:
		if _window.texts().is_empty():
			break
		for line: String in _window.texts():
			if line.begins_with("# "):
				_window.line_with(line).box.toggled_to.emit(true)
		_window.tool_button("delete").pressed.emit()
		if question.visible:
			question.alternative_button().pressed.emit()
		await _until(func() -> bool: return _main.toasts().toast_texts().has(tr("Cleaned up")))
		await _frames(30)
		_main.toasts().close_all()
		Actions.run_action(&"repo.clean_up")
		await _listed()
	await _shot_window("nothing")
	_window.hide()
	_main.close_tab(0)
	await _frames(10)


## Shows worktree `folder`, types at the start of its `file` in Search's
## preview and shows the main worktree again.
func _type_in(folder: String, file: String) -> void:
	_page.show_worktree(folder)
	await _until(func() -> bool: return _page.active_view().session.is_ready())
	var session: RepoSession = _page.active_view().session
	_page.active_view().open_search("one")
	var list: SearchResultsList = _page.active_view().search().results()
	var line: Callable = func() -> int:
		for row: int in list.row_count():
			var data: Dictionary = list.row_data(row)
			if String(data.get("path", "")) == file and String(data.get("kind", "")) == "line":
				return int(data["line"])
		return -1
	await _until(func() -> bool: return int(line.call()) >= 0)
	session.repo_search_select(int(line.call()))
	await _until(func() -> bool:
		return String(session.repo_search_preview_info().get("path", "")) == file and session.draft_begin("search") \
				and bool(session.draft_status_in("search").get("ready", false)))
	session.draft_replace(Vector2i(0, 0), Vector2i(0, 0), "typed ", "type")
	await _until(func() -> bool: return _page.changes().unsaved().is_unsaved(file))
	_page.show_worktree(_repo)
	await _until(func() -> bool: return _page.session.is_ready() and Actions.is_enabled(&"repo.clean_up"))


## Waits for the list and every folder's size.
func _listed() -> void:
	await _until(func() -> bool: return not _window.is_loading())
	await _frames(40)


## A repository and its remote in `work`. Finished: LONG (merged, pushed,
## with a worktree and a shelf), `changed-colors` (merged, its worktree has
## three changed files), `clashing` (merged, its worktree in a conflicted
## merge), `docs-typo` (squash-merged, its remote branch with one more
## commit), `moved-on` (merged; pushed to since the last fetch), `spike`
## (upstream gone, two commits main lacks). `parser` is live but unused for
## weeks, `look` detached, `lost` without its folder; shelves of LONG, of
## the deleted `dead` and an old one of `parser`.
func _build_repo(work: String) -> void:
	_repo = work.path_join("app")
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(work, ["init", "-q", "--bare", "-b", "main", "origin.git"])
	_git(_repo, ["init", "-q", "-b", "main"])
	_git(_repo, ["config", "user.name", "Ada Lovelace"])
	_git(_repo, ["config", "user.email", "ada@example.com"])
	_git(_repo, ["config", "core.autocrlf", "false"])
	_git(_repo, ["remote", "add", "origin", "../origin.git"])
	_write(_repo, "README.md", "# app\n")
	_write(_repo, "colors.txt", "red\ngreen\nblue\n")
	_write(_repo, ".gitignore", "/build/\n")
	_commit("Add app")
	for branch: String in [LONG, "changed-colors", "clashing", "docs-typo", "moved-on"]:
		_git(_repo, ["checkout", "-q", "-b", branch])
		_write(_repo, branch.get_file() + ".txt", "one\n")
		_commit("Work on " + branch.get_file())
		if branch == "docs-typo":
			_write(_repo, branch + ".txt", "one\ntwo\n")
			_commit("More of it")
		_git(_repo, ["checkout", "-q", "main"])
		if branch == "docs-typo":
			_git(_repo, ["merge", "-q", "--squash", branch])
			_commit("Fix the docs")
		else:
			_git(_repo, ["merge", "-q", "--no-ff", "-m", "Merge " + branch, branch])
	for branch: String in ["spike", "parser", "clash"]:
		# `clash` leaves from the first commit: merging it stops on a conflict.
		_git(_repo, ["checkout", "-q", "-b", branch, "main~5" if branch == "clash" else "main"])
		_write(_repo, "clashing.txt" if branch == "clash" else branch + ".txt", branch + "\n")
		_commit("Try " + branch)
		if branch == "spike":
			_write(_repo, "spike.txt", "spike\nmore\n")
			_commit("Try more")
		_git(_repo, ["checkout", "-q", "main"])
	_git(_repo, ["push", "-q", "-u", "origin", "main", LONG, "docs-typo", "moved-on", "spike", "parser"])
	# One more commit on origin/docs-typo, fetched; origin/spike deleted.
	var other: String = work.path_join("other")
	_git(work, ["clone", "-q", "origin.git", "other"])
	_push_from(other, "docs-typo")
	_git(other, ["push", "-q", "origin", "--delete", "spike"])
	_git(_repo, ["fetch", "-q", "--prune"])
	_push_from(other, "moved-on")

	_shelve("dead", "Try the other layout", 20)
	_shelve(LONG, "Password hints", 6)
	_shelve("parser", "Old parser notes", 150)
	for entry: Array in [["login-form", LONG], ["colors", "changed-colors"], ["clashing", "clashing"], ["parser", "parser"]]:
		_git(_repo, ["worktree", "add", "-q", "../" + String(entry[0]), entry[1]])
	for folder: String in ["look", "lost"]:
		_git(_repo, ["worktree", "add", "-q", "--detach", "../" + folder])
	_fill(work.path_join("login-form"), 37)
	_fill(work.path_join("parser"), 5)
	for file: String in ["colors.txt", "palette.txt", "theme.txt"]:
		_write(work.path_join("colors"), file, "teal\n")
	_git(work.path_join("clashing"), ["merge", "-q", "clash"])
	_age(work.path_join("parser"), 36)
	_age(work.path_join("look"), 23)
	_remove_tree(work.path_join("lost"))


func _push_from(clone: String, branch: String) -> void:
	_git(clone, ["checkout", "-q", branch])
	_git(clone, ["-c", "user.name=Grace Hopper", "-c", "user.email=grace@example.com",
			"commit", "-q", "--allow-empty", "-m", "One more"])
	_git(clone, ["push", "-q", "origin", branch])


## A stash of two files made `days` ago, named as gitbello names a shelf.
func _shelve(branch: String, title: String, days: int) -> void:
	var date: String = "%d +0000" % (int(Time.get_unix_time_from_system()) - days * 86400)
	OS.set_environment("GIT_AUTHOR_DATE", date)
	OS.set_environment("GIT_COMMITTER_DATE", date)
	_write(_repo, "README.md", "# %s\n" % title)
	_write(_repo, "colors.txt", title + "\n")
	_git(_repo, ["stash", "push", "-q", "-m", "gitbello-shelf: %s: %s" % [branch, title]])
	OS.unset_environment("GIT_AUTHOR_DATE")
	OS.unset_environment("GIT_COMMITTER_DATE")


## An ignored build of `megabytes` in worktree `folder`.
func _fill(folder: String, megabytes: int) -> void:
	DirAccess.make_dir_recursive_absolute(folder.path_join("build"))
	var file: FileAccess = FileAccess.open(folder.path_join("build/app.bin"), FileAccess.WRITE)
	var chunk: PackedByteArray = PackedByteArray()
	chunk.resize(1 << 20)
	for i: int in megabytes:
		file.store_buffer(chunk)
	file.close()


## Makes the worktree in `folder` look last used `days` ago: its index and
## reflog dated then, by the `touch` of git's own shell.
func _age(folder: String, days: int) -> void:
	var stamp: String = Time.get_datetime_string_from_unix_time(int(Time.get_unix_time_from_system()) - days * 86400)
	var short: String = stamp.substr(0, 16).replace("-", "").replace("T", "").replace(":", "")
	_git(folder, ["-c", "alias.age=!d=$(git rev-parse --absolute-git-dir) && touch -t %s $d/index $d/logs/HEAD" % short,
			"age"])


func _commit(subject: String) -> void:
	_git(_repo, ["add", "-A"])
	_git(_repo, ["commit", "-q", "-m", subject])


static func _write(folder: String, file: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(folder.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


static func _remove_tree(path: String) -> void:
	var dir: DirAccess = DirAccess.open(path)
	dir.include_hidden = true
	for file: String in dir.get_files():
		DirAccess.remove_absolute(path.path_join(file))
	DirAccess.remove_absolute(path)


static func _git(dir: String, args: PackedStringArray) -> void:
	var output: Array = []
	var code: int = OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	if code != 0 and args[0] != "merge":
		printerr("cleanup_screenshots: git %s: %s" % [args, output])


func _shot_menu(step: String) -> void:
	var bar: AppMenuBar = _main.menu_bar()
	bar.labels("Repository")
	var popup: ActionMenu = bar.menu("Repository")
	var anchor: Vector2i = Vector2i(140, int(bar.get_global_rect().end.y))
	popup.popup(Rect2i(Vector2i(bar.get_screen_position()) + anchor, Vector2i.ZERO))
	await _frames(12)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	var menu: Image = popup.get_texture().get_image()
	menu.convert(image.get_format())
	image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), anchor)
	_save(image, step)
	print("  items: ", popup.top_labels())
	popup.hide()


func _shot_window(step: String, wait: int = 12) -> void:
	await _shot_any(step, _window, wait)
	print("  delete: ", _window.tool_button("delete").text)
	for line: String in _window.texts():
		print("    ", line)


func _shot_form(step: String, form: FormDialog) -> void:
	await _shot_any(step, form)
	print("  ", form.title, " · ", form.item_texts(), " · ", form.button_texts(), " · ", form.question_text())


func _shot_app(step: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	_save(image, step)
	var part: Image = image.get_region(Rect2i(image.get_width() - 520, image.get_height() - 320, 520, 320))
	part.resize(1040, 640, Image.INTERPOLATE_NEAREST)
	part.save_png(_out.path_join("%02d-%s-2x.png" % [_step, step + _suffix]))
	var toasts: Toasts = _main.toasts()
	print("  toasts: ", toasts.toast_texts(), " · ", toasts.toast_names(), " · ", toasts.toast_messages(), " · ",
			toasts.fix_labels())


func _shot_any(step: String, window: Window, wait: int = 12) -> void:
	await _frames(wait)
	await RenderingServer.frame_post_draw
	var image: Image = window.get_texture().get_image()
	_save(image, step)
	image.resize(image.get_width() * 2, image.get_height() * 2, Image.INTERPOLATE_NEAREST)
	image.save_png(_out.path_join("%02d-%s-2x.png" % [_step, step + _suffix]))


func _save(image: Image, step: String) -> void:
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step + _suffix])
	image.save_png(path)
	print("SHOT ", path)


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		printerr("cleanup_screenshots: timed out at shot %d" % _step)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
