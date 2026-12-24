extends Node
## Scrolling, in numbered shots: middle-click autoscroll in the commit
## description, the hook output, History's commit message and the Markdown
## preview; K bringing History's and Changes' selected rows back, and K
## typing in the search field; then the light theme. (That a scroll closes
## the tooltip under the mouse is checked by `tooltip_scroll_smoke`.) Pass
## --repo=<the repository of tests/visual/scrolling_prep.sh>
## --out=<directory>, with GITBELLO_CONFIG set to a scratch config, windowed
## (it saves the Markdown mode; read-only on the repository). While it
## autoscrolls the speed follows the OS cursor, which is far from the
## off-screen window: those shots scroll at full speed.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 1
var _main: Main = null
var _mouse: Vector2 = Vector2.ZERO


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty():
		printerr("scrolling_screenshots: pass --repo=<repo> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	Actions.run_action(&"view.theme_dark")
	var page: RepoTab = _main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.change_count() >= 60):
		return
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	var list: ChangeList = changes.list()
	list.select_only(0)
	await _settle(30)
	get_viewport().notify_mouse_entered()
	var auto: AutoScroll = AutoScroll.of(get_viewport())

	# #27: the long texts autoscroll.
	var box: CommitBox = changes.commit_box()
	var body: TextEdit = box.find_child("Body", true, false) as TextEdit
	var output: TextEdit = box.find_child("Output", true, false) as TextEdit
	body.text = _lines("Description line", 60)
	output.text = _lines("hook: check", 60)
	output.show()
	await _settle(10)
	await _autoscroll_shot("commit-description-autoscroll", body, auto)
	await _autoscroll_shot("hook-output-autoscroll", output, auto)
	output.hide()
	body.text = ""

	page.show_view(WorktreeView.View.HISTORY)
	var history: HistoryView = page.history()
	var commits: CommitList = history.commit_list()
	if not await _wait(func() -> bool: return commits.row_count() >= 150):
		return
	commits.select_only(4)
	if not await _wait(func() -> bool: return history.details().summary_text() == "Migrate the order tables"):
		return
	await _settle(20)
	var message: RichTextLabel = history.details().header().find_child("Body", true, false) as RichTextLabel
	await _autoscroll_shot("commit-message-autoscroll", message, auto)

	page.show_view(WorktreeView.View.CHANGES)
	var readme: int = -1
	for row: int in list.row_count():
		if list.path_at(row) == "README.md":
			readme = row
	list.select_only(readme)
	var panel: DiffPanel = changes.diff_panel()
	if not await _wait(func() -> bool: return panel.viewer() == "markdown"):
		return
	panel.choose_mode("preview")
	var preview: MarkdownDiffView = panel.markdown_view()
	if not await _wait(func() -> bool: return preview.block_count() > 0 and preview.built_count() == preview.block_count()):
		return
	await _settle(20)
	await _autoscroll_shot("markdown-preview-autoscroll", preview, auto)
	panel.choose_mode("unified")

	# #25: K scrolls the focused list back to its selected row.
	page.show_view(WorktreeView.View.HISTORY)
	commits.select_only(75)
	commits.set_scroll_offset(commits.max_scroll_offset())
	commits.grab_focus()
	await _settle(20)
	_shot("history-selection-out-of-view")
	_press("K")
	await _settle(10)
	_shot("history-k-reveals-selection")
	print("history: row 75 at %.0f of %.0f px" % [commits.row_top(75) - commits.scroll_offset(), commits.size.y])

	var search: LineEdit = history._search.text_box()
	commits.set_scroll_offset(0.0)
	search.grab_focus()
	await _settle(5)
	_type("k")
	await _settle(30)
	_shot("k-types-in-search")
	print("search: %s, list at %.0f" % [search.text, commits.scroll_offset()])
	history._search.set_text("")
	await _settle(10)

	page.show_view(WorktreeView.View.CHANGES)
	list.select_only(45)
	list.set_scroll_offset(0.0)
	list.grab_focus()
	await _settle(20)
	_shot("changes-selection-out-of-view")
	_press("K")
	await _settle(10)
	_shot("changes-k-reveals-selection")

	Actions.run_action(&"view.theme_light")
	await _settle(30)
	_shot("light-changes")

	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


## Middle-clicks `target`'s upper part and shoots it a few frames into the
## autoscroll.
func _autoscroll_shot(file_name: String, target: Control, auto: AutoScroll) -> void:
	if target == null or not target.is_visible_in_tree():
		printerr("scrolling_screenshots: %s: nothing to scroll" % file_name)
		return
	var rect: Rect2 = target.get_global_rect()
	_move(rect.position + Vector2(rect.size.x / 2.0, minf(40.0, rect.size.y / 3.0)))
	await _settle(2)
	_middle_click()
	await _settle(6)
	print("%s: axes %s, autoscrolling %s: %s" % [file_name, AutoScroll.scroll_axes(target), auto.target() == target,
			auto.target()])
	_shot(file_name)
	auto.stop()
	await _settle(4)


func _lines(prefix: String, count: int) -> String:
	var lines: PackedStringArray = PackedStringArray()
	for i: int in count:
		lines.append("%s %d" % [prefix, i + 1])
	return "\n".join(lines)


func _shot(file_name: String) -> void:
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	get_viewport().get_texture().get_image().save_png(path)
	print("SHOT ", path)


func _move(at: Vector2) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	motion.global_position = at
	motion.relative = at - _mouse
	_mouse = at
	get_viewport().push_input(motion, true)


func _middle_click() -> void:
	for pressed: bool in [true, false]:
		var click: InputEventMouseButton = InputEventMouseButton.new()
		click.button_index = MOUSE_BUTTON_MIDDLE
		click.pressed = pressed
		click.button_mask = MOUSE_BUTTON_MASK_MIDDLE if pressed else 0
		click.position = _mouse
		click.global_position = _mouse
		get_viewport().push_input(click, true)


func _press(shortcut: String) -> void:
	var event: InputEventKey = Shortcuts.parse(shortcut)
	event.physical_keycode = event.keycode
	get_viewport().push_input(event)
	var release: InputEventKey = event.duplicate() as InputEventKey
	release.pressed = false
	get_viewport().push_input(release)


func _type(text: String) -> void:
	for ch: String in text:
		var event: InputEventKey = InputEventKey.new()
		event.pressed = true
		event.keycode = OS.find_keycode_from_string(ch.to_upper())
		event.physical_keycode = event.keycode
		event.unicode = ch.unicode_at(0)
		get_viewport().push_input(event)
		var release: InputEventKey = event.duplicate() as InputEventKey
		release.pressed = false
		get_viewport().push_input(release)


func _settle(frames: int) -> void:
	for i: int in frames:
		await get_tree().process_frame


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("scrolling_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true
