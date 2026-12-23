extends Node
## The Git log tab (docs/GIT_LOG.md) in numbered shots, dark then light, each
## with a 2x crop: the empty log, a commit's details, a rejected push (its
## checks folded, then open), the background fold opened, a running fetch with
## Stop, a background failure that repeats, the filter marking output, no
## match, Failed, one repository, the options popover, a row's and the tab's
## menu (drawn in), the minimum window width, a rejected push's toast and its
## Details with Show in Git log (2x), and Clear log…'s question. Each shot
## prints the rows and the details.
## Builds two repositories with remotes in `<work>`, commits and pushes there
## and clears the log: pass --work=<empty dir> --out=<dir> and launch windowed
## with `GITBELLO_CONFIG` and `GIT_CONFIG_GLOBAL` set to scratch files (it
## quits without them; the script writes an identity into the latter).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 40_000

var _out: String = ""
var _step: int = 0
var _work: String = ""
var _main: Main = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	# Every frame draws, also when nothing changes: the shots wait for one.
	OS.low_processor_usage_mode = false
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			_work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	var global: String = OS.get_environment("GIT_CONFIG_GLOBAL")
	if _work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty() or global.is_empty():
		printerr("git_log_screenshots: pass --work=<empty dir> --out=<dir> with GITBELLO_CONFIG and GIT_CONFIG_GLOBAL set")
		get_tree().quit(2)
		return
	var identity: FileAccess = FileAccess.open(global, FileAccess.WRITE)
	identity.store_string("[user]\n\tname = Sam Rivera\n\temail = sam@example.com\n[init]\n\tdefaultBranch = main\n")
	identity.close()
	DirAccess.make_dir_recursive_absolute(_out)
	Core.set_settings({"auto_fetch_minutes": 0})
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await _frames(4)
	while _main.tab_bar().tab_count > 0:
		_main.close_tab(0)
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		await _walk(theme)
	get_tree().quit(0)


func _walk(theme: String) -> void:
	var orbit: String = _build("orbit-" + theme)
	var atlas: String = _build("atlas-" + theme)
	Core.clear_git_log()
	Actions.run_action(&"view.git_log")
	var log_page: GitLogPage = _main.git_log()
	var list: GitLogList = log_page.list()
	var details: GitLogDetails = log_page.details()
	await _shot("empty-" + theme)

	# Work in both repositories: commits, a push, a rejected push.
	var other: RepoTab = await _open(atlas)
	_write(atlas, "tiles.txt", "one\ntwo\n")
	other.session.refresh()
	await _until(func() -> bool: return other.session.can_push())
	Actions.run_action(&"sync.push")
	await _until(func() -> bool: return _pushed("ok"))
	var page: RepoTab = await _open(orbit)
	await _until(func() -> bool: return page.session.can_push())
	Actions.run_action(&"sync.push")
	await _until(func() -> bool: return _details_button() != null)
	await _shot("toast-" + theme, true)
	_details_button().pressed.emit()
	await _frames(12)
	var error: ErrorDetails = null
	for child: Node in _main.toasts().get_children():
		if child is ErrorDetails:
			error = child as ErrorDetails
	if error != null:
		await _shot_window(error.form(), "error-details-" + theme)
		error.form().alternative_button().pressed.emit()
	await _shot("rejected-push-" + theme)
	details.toggle_checks()
	await _shot("rejected-push-checks-open-" + theme)
	details.toggle_checks()

	list.select_only(_row("Push · main", 1))
	await _shot("push-" + theme)
	var fold: int = _row(" in background")
	if fold >= 0:
		list.toggle_fold(fold)
		await _shot("background-open-" + theme)
		list.toggle_fold(_row(" in background"))

	# A fetch that takes a while.
	_git(orbit, ["config", "remote.origin.uploadpack", "sleep 9; git-upload-pack"])
	page.session.fetch()
	await _until(func() -> bool: return String(list.row_data(0).get("kind", "")) == "running")
	list.set_scroll_offset(0.0)
	list.select_only(0)
	await get_tree().create_timer(2.5).timeout
	await _shot("running-" + theme)
	Actions.run_action(&"git_log.stop")
	await _until(func() -> bool: return String(list.row_data(0).get("kind", "")) != "running")
	await _shot("stopped-" + theme)
	_git(orbit, ["config", "--unset", "remote.origin.uploadpack"])

	if theme == "dark":
		await _repeats(orbit, list)

	log_page.filter_field().set_text("rejected")
	list.select_only(1)
	await _shot("filter-" + theme)
	log_page.filter_field().set_text("nothing has this")
	await _shot("no-match-" + theme)
	log_page.clear_filters()
	log_page.failed_chip().button_pressed = true
	await _shot("failed-" + theme)
	log_page.failed_chip().button_pressed = false
	for path: String in Core.git_log_repositories():
		if path.replace("\\", "/").ends_with("atlas-" + theme):
			log_page.show_repository(path)
	await _shot("one-repository-" + theme)
	log_page.clear_filters()

	log_page.filter_field().open_options()
	await _frames(6)
	await _shot("options-" + theme, false, log_page.filter_field().options_popover(),
			log_page.filter_field().options_button().get_global_rect().end - Vector2(300.0, 0.0))
	log_page.filter_field().options_popover().hide()
	list.select_only(_row("Push · main"))
	var menu: ActionMenu = log_page.row_menu()
	menu.open(GitLogPage.ROW_MENU, Vector2(300.0, 200.0))
	await _shot("row-menu-" + theme, false, menu, Vector2(300.0, 160.0))
	menu.hide()
	for index: int in _main.tab_bar().tab_count:
		if _main.tab_bar().get_tab_title(index).strip_edges() == tr("Git log"):
			_main.open_tab_menu(index, Vector2(120.0, 60.0))
	await _shot("tab-menu-" + theme, false, _main.tab_menu(), Vector2(120.0, 40.0))
	_main.tab_menu().hide()

	var full: Vector2i = DisplayServer.window_get_size()
	DisplayServer.window_set_size(Main.MIN_WINDOW_SIZE)
	await _shot("minimum-width-" + theme)
	DisplayServer.window_set_size(full)
	await _frames(4)
	Actions.run_action(&"git_log.clear")
	await _frames(6)
	await _shot_window(_main.clear_git_log_form(), "clear-question-" + theme)
	_main.clear_git_log_form().hide()
	_main.toasts().close_all()
	await _frames(4)
	while _main.tab_bar().tab_count > 1:
		_main.close_tab(_main.tab_bar().tab_count - 1 if _main.tab_bar().current_tab == 0 else 0)
		await _frames(2)


## An auto-fetch that fails twice (two minutes): one row that counts.
func _repeats(repo: String, list: GitLogList) -> void:
	_git(repo, ["remote", "set-url", "origin", "../moved away.git"])
	Core.set_settings({"auto_fetch_minutes": 1})
	var deadline: int = Time.get_ticks_msec() + 180_000
	while _row("×2") < 0 and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	Core.set_settings({"auto_fetch_minutes": 0})
	list.select_only(_row("×2"))
	await _shot("repeated-failure-dark")
	_git(repo, ["remote", "set-url", "origin", "../orbit-dark.git"])


## A repository one commit ahead of its remote; an orbit's remote refuses
## pushes to main.
func _build(repo_name: String) -> String:
	var repo: String = _work.path_join(repo_name)
	var remote: String = _work.path_join(repo_name + ".git")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(_work, ["init", "-q", "--bare", remote])
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, "tiles.txt", "one\n")
	_git(repo, ["add", "-A"])
	_git(repo, ["commit", "-q", "-m", "Start the tiles"])
	# Relative: git's messages show no folder of this machine.
	_git(repo, ["remote", "add", "origin", "../%s.git" % repo_name])
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_git(repo, ["commit", "-q", "--allow-empty", "-m", "Keep the camera inside the map when it is smaller than the window"])
	if repo_name.begins_with("orbit"):
		_write(remote, "hooks/pre-receive", "#!/bin/sh\necho 'main is protected: open a pull request instead' >&2\nexit 1\n")
	return repo


func _open(path: String) -> RepoTab:
	var page: RepoTab = _main.open_repo(path)
	await _until(func() -> bool: return page.session != null and page.session.is_ready())
	return page


## Whether the newest push ended as `state`: read from the core, since the
## tab's list waits while another tab shows.
func _pushed(state: String) -> bool:
	for data: Dictionary in Core.git_log_rows(0, int(Core.git_log_counts()["rows"])):
		if String(data.get("label", "")) == "push":
			return String(data["state"]) == state
	return false


## The `nth` row whose text has `part` (0 the first), or -1.
func _row(part: String, nth: int = 0) -> int:
	var texts: PackedStringArray = (_main.git_log() as GitLogPage).list().texts()
	var left: int = nth
	for i: int in texts.size():
		if texts[i].contains(part):
			if left == 0:
				return i
			left -= 1
	return -1


func _details_button() -> Button:
	for node: Node in _main.toasts().find_children("*", "Button", true, false):
		if (node as Button).tooltip_text == tr("Details"):
			return node as Button
	return null


func _shot(step: String, whole: bool = false, popup: Window = null, at: Vector2 = Vector2.ZERO) -> void:
	await _frames(24)
	await RenderingServer.frame_post_draw
	var image: Image = get_viewport().get_texture().get_image()
	if popup != null:
		var drawn: Image = popup.get_texture().get_image()
		drawn.convert(image.get_format())
		var where: Vector2i = Vector2i(at)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - drawn.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - drawn.get_height()))
		image.blit_rect(drawn, Rect2i(Vector2i.ZERO, drawn.get_size()), where)
	var path: String = _save(image, step)
	var log_page: GitLogPage = _main.git_log()
	if not whole and popup == null and log_page.is_visible_in_tree():
		_crop(image, path, "-list", log_page.list().get_global_rect() if log_page.list().visible else log_page.get_global_rect())
		_crop(image, path, "-details", log_page.details().get_global_rect())
	print("SHOT ", path)
	if popup is ActionMenu:
		print("  menu: ", ", ".join((popup as ActionMenu).labels(true)))
	print("  rows: ", " | ".join(log_page.list().texts().slice(0, 14)))
	print("  details: ", log_page.details().title_text(), " | ", log_page.details().facts_text(), " | ",
			log_page.details().error_text(), " | ", log_page.details().text().replace("\n", " ⏎ ").left(600))


func _shot_window(window: Window, step: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	var image: Image = window.get_texture().get_image()
	image.resize(image.get_width() * 2, image.get_height() * 2, Image.INTERPOLATE_NEAREST)
	print("SHOT ", _save(image, step), " · ", window.title, " · ", (window as FormDialog).question_text(), " · ",
			(window as FormDialog).button_texts())


func _crop(image: Image, path: String, suffix: String, area: Rect2) -> void:
	var rect: Rect2i = Rect2i(area).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if not rect.has_area():
		return
	rect.size.y = mini(rect.size.y, 360)
	var crop: Image = image.get_region(rect)
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(path.trim_suffix(".png") + suffix + ".png")


func _save(image: Image, step: String) -> String:
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	return path


func _until(condition: Callable) -> void:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		printerr("git_log_screenshots: timed out after shot %d" % _step)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


static func _write(dir: String, file: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(dir.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


static func _git(dir: String, args: Array[String]) -> void:
	var output: Array = []
	if OS.execute("git", PackedStringArray(["-C", dir]) + PackedStringArray(args), output, true) != 0:
		printerr("git_log_screenshots: git %s: %s" % [" ".join(PackedStringArray(args)), output])
