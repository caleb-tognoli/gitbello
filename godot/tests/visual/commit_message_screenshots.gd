extends Node
## Captures History's commit message and rewording in place in numbered shots,
## dark then light, each with a 2x crop of the details, on a repository built
## in `<work>`: "Base" pushed, then "Parse the tail" (a message with
## paragraphs, bullets and trailers, one a co-author) and HEAD "Tidy the
## reader" not pushed. Shots: the message with its trailer block, the split
## dragged up (the message cut, with room for one to five lines), the "+N
## lines" chip hovered, the message scrolled by the wheel, Base's longer
## message cut and then scrolling after the chip's click, the hover outline on
## HEAD's summary, the summary being edited, Shift+Enter's message field, the Reword / Discard / Cancel
## question before leaving History (drawn in), the reworded commit selected,
## and a pushed commit (no outline); each shot prints what the header shows.
## The message names a web page and Base's short hash: both are links (their
## spans printed), and a right-click on the web link adds Open link and Copy
## link to the text's menu (drawn in).
## Pass --work=<empty dir> --out=<directory> and launch windowed with
## GITBELLO_CONFIG set to a scratch file. It rewords and undoes a commit there.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
## `%s`: Base's short hash.
const MESSAGE: String = "Parse the tail\n\nThe last token was dropped when the input ended without a newline, " \
		+ "so the parser now reads the tail before it closes the stream. Follows up %s; see " \
		+ "https://example.com/reader/issues/12.\n\n- read the tail before closing\n" \
		+ "- add a test for the end of input\n  (and one for an empty file)\n\n" \
		+ "Co-authored-by: Ada Lovelace <ada@example.com>\nSigned-off-by: Shots <shots@example.com>\nFixes: #12"

## Base's: longer than the chip's click shows.
const LONG_MESSAGE: String = "Base\n\n- read a word\n- read a number\n- read a string\n- read a comment\n" \
		+ "- read a list\n- read a map\n- read a date\n- read a path\n- read a colour\n- read a flag\n" \
		+ "- read an empty line\n- read a tab\n- read a quote\n- read an escape\n\nNothing reads the tail yet."

var _out: String = ""
var _step: int = 1


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("commit_message_screenshots: pass --work=<empty dir> --out=<directory> with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = _build(work)
	get_window().content_scale_factor = 1.0
	get_window().size = Vector2i(1400, 860)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool:
		var tip: String = String(session.status().get("oid", ""))
		return session.is_ready() and not tip.is_empty() and not session.rewrite_messages(tip).is_empty()):
		return
	# The off-screen window never has the OS mouse over it: say it has, so
	# pushed motion finds what is under it.
	get_window().notify_mouse_entered()
	var view: WorktreeView = page.active_view()
	var history: HistoryView = view.history()
	var details: CommitDetails = history.details()
	var header: CommitHeader = details.header()
	var head: String = String(session.status().get("oid", ""))
	var parsed: String = String(session.rewrite_messages(head)["parent"])
	var base: String = _git(repo, ["rev-parse", "main~2"])
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		# The message: paragraphs, bullets, then the trailers apart.
		if not await _show(view, page, header, parsed):
			return
		details.split_offset = 330
		_print_header(header)
		await _shot("message-" + mode, null)
		await _crop("message-crop-" + mode, header, 2)
		# The links, and the text's menu on the web link.
		var links: Array[Dictionary] = header.body_links()
		for link: Dictionary in links:
			print("  link: ", link["kind"], " ", header.shown_body().substr(int(link["start"]),
					int(link["end"]) - int(link["start"])), " -> ", link["target"])
		var web: Dictionary = {}
		for link: Dictionary in links:
			if String(link["kind"]) == "url":
				web = link
		var body: RichTextLabel = header.body_label()
		body.meta_hover_started.emit(web)
		var right: InputEventMouseButton = InputEventMouseButton.new()
		right.button_index = MOUSE_BUTTON_RIGHT
		right.pressed = true
		body.gui_input.emit(right)
		var menu: PopupMenu = body.get_menu()
		var items: PackedStringArray = PackedStringArray()
		for index: int in menu.item_count:
			items.append("---" if menu.is_item_separator(index) else menu.get_item_text(index))
		print("  link menu: ", items)
		var menu_at: Vector2 = body.get_global_rect().position + Vector2(160, 24)
		menu.popup(Rect2i(Vector2i(get_window().position + Vector2i(menu_at)), Vector2i.ZERO))
		await _shot("link-menu-" + mode, menu, menu_at)
		menu.hide()
		body.meta_hover_ended.emit(web)
		# The split dragged up: the message is cut after its last whole line,
		# with a line of room, then with two to five.
		details.split_offset = 0
		details.clamp_split_offset()
		if not await _wait(func() -> bool: return header.is_cut()):
			return
		await _shot("cut-" + mode, null)
		var least: int = int(header.size.y)
		for room: int in [1, 5, 4, 3, 2]:
			details.split_offset = least + (room - 1) * 22 + (9 if room > 1 else 0)
			for frame: int in 5:
				await get_tree().process_frame
			print("  cut: ", header.cut_text().c_escape(), " [", header.more_button().text, "]")
			await _crop("cut-%d-crop-%s" % [room, mode], header, 2)
		var chip: Vector2 = header.more_button().get_global_rect().get_center()
		# Pushed motion hovers only in a window that embeds its popups (else
		# the OS mouse says what is under it).
		get_window().gui_embed_subwindows = true
		_move_mouse(chip)
		await _crop("chip-hover-crop-" + mode, header, 2)
		print("  chip hovered: ", header.more_button().is_hovered(), " tooltip: ", header.more_button().tooltip_text)
		# The wheel over it scrolls the message where it is.
		var wheel: InputEventMouseButton = InputEventMouseButton.new()
		wheel.button_index = MOUSE_BUTTON_WHEEL_DOWN
		wheel.factor = 1.0
		wheel.pressed = true
		wheel.position = chip
		wheel.global_position = chip
		get_viewport().push_input(wheel, true)
		for frame: int in 5:
			await get_tree().process_frame
		print("  after the wheel: cut ", header.is_cut(), ", scrolled ", header.body_label().get_v_scroll_bar().value)
		_move_mouse(Vector2(700, 800))
		await _crop("wheel-crop-" + mode, header, 2)
		get_window().gui_embed_subwindows = false
		header.fit_body()
		if not await _wait(func() -> bool: return not header.body_label().scroll_active):
			return
		print("  fitted: split at ", details.split_offset)
		# A message longer than the chip's click shows: cut, then scrolling.
		if not await _show(view, page, header, base):
			return
		if not await _wait(func() -> bool: return header.is_cut()):
			return
		await _crop("long-cut-crop-" + mode, header, 2)
		header.more_button().pressed.emit()
		for frame: int in 5:
			await get_tree().process_frame
		print("  long: cut ", header.is_cut(), ", scrolls ", header.body_label().scroll_active, ", split at ", details.split_offset)
		await _shot("long-scrolls-" + mode, null)
		# HEAD: the outline under the mouse, then editing in place.
		if not await _show(view, page, header, head) or not await _wait(func() -> bool: return header.can_edit()):
			return
		header.summary_label().mouse_entered.emit()
		print("  can edit: ", header.can_edit())
		await _crop("hover-" + mode, header, 2)
		_click(header.summary_label(), Vector2(60, 8))
		header.summary_edit().text = "Tidy the reader's loop"
		header.summary_edit().set_caret_column(header.summary_edit().text.length())
		print("  editing: ", header.is_editing(), " field: ", header.summary_edit().text)
		await _shot("editing-" + mode, null)
		await _crop("editing-crop-" + mode, header, 2)
		_key(header.summary_edit(), KEY_ENTER, false, true)
		header.body_edit().text = "One loop instead of two.\n\n- no copy of the buffer"
		header.body_edit().set_caret_line(2)
		header.body_edit().set_caret_column(24)
		print("  message field: ", header.body_edit().visible, " focused: ", header.body_edit().has_focus())
		await _crop("message-field-" + mode, header, 2)
		# Leaving History asks first.
		view.show_view(WorktreeView.View.CHANGES)
		if not await _wait(func() -> bool: return history.leave_dialog() != null):
			return
		var dialog: FormDialog = history.leave_dialog()
		print("  question: ", dialog.title, " / ", dialog.question_text(), " / ", dialog.button_texts())
		var centre: Vector2 = (Vector2(get_window().size) - Vector2(dialog.size)) / 2.0
		await _shot("leave-" + mode, dialog, centre)
		history.answer_leave("cancel")
		# Ctrl+Enter rewords; History keeps the new commit selected.
		header.begin_edit(header.body_edit())
		_key(header.body_edit(), KEY_ENTER, true)
		if not await _wait(func() -> bool:
			var now: String = String(session.status().get("oid", ""))
			return now != head and header.commit_oid() == now and not header.is_editing()):
			return
		_print_header(header)
		await _shot("reworded-" + mode, null)
		await _crop("reworded-crop-" + mode, header, 2)
		# A pushed commit: read-only, no outline.
		if not await _show(view, page, header, base):
			return
		header.summary_label().mouse_entered.emit()
		print("  pushed: can edit ", header.can_edit(), ", reason: ",
				Actions.get_action(&"commit.reword_inline").disabled_reason())
		await _crop("pushed-" + mode, header, 2)
		header.summary_label().mouse_exited.emit()
		# Back to before the reword for the next theme.
		if not await _wait(func() -> bool: return Actions.is_enabled(&"commit.undo")):
			return
		Actions.run_action(&"commit.undo")
		if not await _wait(func() -> bool: return String(session.status().get("oid", "")) == head):
			return
	Actions.run_action(&"view.theme_dark")
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## Builds `<work>/repo` with its remote `<work>/remote.git`; returns the repo.
func _build(work: String) -> String:
	var repo: String = work.path_join("repo")
	var remote: String = work.path_join("remote.git")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(work, ["init", "-q", "--bare", "-b", "main", remote])
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Shots"])
	_git(repo, ["config", "user.email", "shots@example.com"])
	_git(repo, ["remote", "add", "origin", remote])
	_commit(repo, "reader.txt", "read\n", LONG_MESSAGE)
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_commit(repo, "reader.txt", "read\ntail\n", MESSAGE % _git(repo, ["rev-parse", "--short=7", "HEAD"]))
	_commit(repo, "reader.txt", "read tail\n", "Tidy the reader")
	return repo


func _commit(repo: String, file: String, text: String, message: String) -> void:
	var handle: FileAccess = FileAccess.open(repo.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()
	var note: String = repo.path_join(".git/shot-message")
	handle = FileAccess.open(note, FileAccess.WRITE)
	handle.store_string(message)
	handle.close()
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-F", note])


func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


## Shows commit `oid` in History and waits for its details.
func _show(view: WorktreeView, page: RepoTab, header: CommitHeader, oid: String) -> bool:
	view.show_in_history(oid, true)
	return await _wait(func() -> bool:
		return String(page.commit_target().get("hash", "")) == oid and header.commit_oid() == oid)


func _print_header(header: CommitHeader) -> void:
	print("  summary: ", header.summary_text())
	for line: String in header.shown_body().split("\n"):
		print("  | ", line)


func _move_mouse(at: Vector2) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	motion.global_position = at
	get_viewport().push_input(motion, true)


func _click(label: Control, at: Vector2) -> void:
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	click.position = at
	label.gui_input.emit(click)


func _key(field: Control, keycode: Key, command: bool = false, shift: bool = false) -> void:
	var key: InputEventKey = InputEventKey.new()
	key.keycode = keycode
	key.pressed = true
	key.shift_pressed = shift
	if command:
		if OS.get_name() == "macOS":
			key.meta_pressed = true
		else:
			key.ctrl_pressed = true
	field.gui_input.emit(key)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("commit_message_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## A `scale`x crop of `control`, with a little room around it.
func _crop(file_name: String, control: Control, scale: int) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var full: Image = get_viewport().get_texture().get_image()
	var rect: Rect2i = Rect2i(control.get_global_rect().grow(6)).intersection(Rect2i(Vector2i.ZERO, full.get_size()))
	var image: Image = full.get_region(rect)
	image.resize(image.get_width() * scale, image.get_height() * scale, Image.INTERPOLATE_NEAREST)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)


## The window, with `popup` (a separate window) drawn in at `at` (its
## top-left in the window; the OS may have moved the real one).
func _shot(file_name: String, popup: Window, at: Vector2 = Vector2.ZERO) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if popup != null and popup.visible:
		var shown: Image = popup.get_texture().get_image()
		shown.convert(image.get_format())
		image.blit_rect(shown, Rect2i(Vector2i.ZERO, shown.get_size()), Vector2i(at))
	elif popup != null:
		printerr("commit_message_screenshots: %s: the popup did not open" % file_name)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)
