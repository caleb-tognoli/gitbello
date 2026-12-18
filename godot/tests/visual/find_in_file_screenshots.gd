extends Node
## Find in file in numbered shots, dark then light: the bar over the Changes
## diff with its count (a 2x crop of the bar), a match in a folded gap and
## the gap opened by F3, the minimap's marks (a 3x crop of the strip), the
## options popover with Match case, no match, side by side, the caret left at
## the match after Escape, Regex (the popover with it on, a regex's matches,
## an invalid pattern and its error line), Ctrl+H's replace row, a replaced
## match and Replace all's toast (a 2x crop; the draft then discarded), the Blame and a History commit.
## Each shot prints the count and the current match. Pass --repo=<CLI fixture
## repo> --out=<directory> and set GITBELLO_CONFIG to a scratch config before
## launching windowed. It writes and commits find.txt and saves the text
## mode: throwaway fixtures only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const FILE: String = "find.txt"

var _out: String = ""
var _step: int = 1
var _diff: DiffView = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty():
		printerr("find_in_file_screenshots: pass --repo=<fixture> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	get_window().size = Vector2i(1400, 860)
	Core.set_diff_mode("text", "unified")
	_write(repo.path_join(FILE), _lines([]))
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and _has_change(page, FILE)):
		return
	session.pick_all(false)
	session.pick_files(PackedStringArray([FILE]), true)
	session.commit("Add find.txt", "", false)
	if not await _wait(func() -> bool: return not _has_change(page, FILE)):
		return
	_write(repo.path_join(FILE), _lines([10, 60]))
	if not await _wait(func() -> bool: return _has_change(page, FILE)):
		return

	var changes: ChangesView = page.changes()
	_diff = changes.diff_view()
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		page.show_view(WorktreeView.View.CHANGES)
		if not await _select(changes, session, FILE):
			return
		var find: DiffFind = _diff.find
		_diff.grab_focus()
		Actions.run_action(&"view.find")
		find.field().set_text("l1")
		if not await _wait(func() -> bool: return find.match_count() == 13):
			return
		await _shot("changes-l1-" + theme, find, "bar")
		await _shot("minimap-marks-" + theme, find, "strip")
		find.field().set_text("l35")
		if not await _wait(func() -> bool: return find.match_count() == 1 and find.current_index() == 0):
			return
		await _shot("match-in-gap-" + theme, find, "bar")
		Actions.run_action(&"diff.find_next")
		if not await _wait(func() -> bool: return _diff.find_current.x >= 0):
			return
		await _shot("gap-opened-" + theme, find, "bar")
		find.field().set_text("l1")
		find.field().set_option("match_case", true)
		if not await _wait(func() -> bool: return find.match_count() == 12):
			return
		find.field().open_options()
		var button: Button = find.field().options_button()
		await _shot("options-match-case-" + theme, find, "", find.field().options_popover(),
				button.get_global_rect().position + Vector2(0, button.size.y + 4))
		find.field().options_popover().hide()
		find.field().set_option("match_case", false)
		find.field().set_text("nothing here")
		if not await _wait(func() -> bool: return find.match_count() == 0):
			return
		await _shot("no-matches-" + theme, find, "bar")
		find.field().set_text("l1")
		_diff.grab_focus()
		Actions.run_action(&"diff.cycle_mode")
		if not await _wait(func() -> bool: return _diff.side_by_side and find.match_count() == 13 \
				and find.current_index() >= 0):
			return
		Actions.run_action(&"diff.find_next")
		Actions.run_action(&"diff.find_next")
		if not await _wait(func() -> bool: return _diff.find_current.x >= 0 and find.current_index() > 0):
			return
		await _shot("side-by-side-" + theme, find, "bar")
		_diff.grab_focus()
		Actions.run_action(&"diff.cycle_mode")
		if not await _wait(func() -> bool: return not _diff.side_by_side and find.match_count() == 13):
			return
		find.field().set_text("l35")
		if not await _wait(func() -> bool: return find.match_count() == 1):
			return
		Actions.run_action(&"diff.find_next")
		if not await _wait(func() -> bool: return _diff.find_current.x >= 0):
			return
		find.field().text_box().grab_focus()
		find.close()
		await _shot("closed-caret-at-match-" + theme, null, "")
		if not await _regex_and_replace(session, find, theme):
			return

		# The Blame of the working copy.
		page.active_view().open_file_history(FILE)
		var file_view: FileView = page.active_view().file_view()
		var blame: BlameView = file_view.blame_view()
		if not await _wait(func() -> bool: return blame.row_count() == 100):
			return
		blame.grab_focus()
		Actions.run_action(&"view.find")
		blame.find.field().set_text("L60")
		if not await _wait(func() -> bool: return blame.find.match_count() == 1):
			return
		Actions.run_action(&"diff.find_next")
		await _shot("blame-" + theme, blame.find, "bar")
		blame.find.close()

		# A History commit.
		page.show_view(WorktreeView.View.HISTORY)
		var commits: CommitList = page.history().commit_list()
		if not await _wait(func() -> bool: return commits.row_count() >= 1):
			return
		commits.select_only(0)
		var details: DiffView = page.history().details().diff_panel().view()
		if not await _wait(func() -> bool: return details.row_count() >= 100):
			return
		details.grab_focus()
		Actions.run_action(&"view.find")
		details.find.field().set_text("l9")
		if not await _wait(func() -> bool: return details.find.match_count() == 11):
			return
		await _shot("history-commit-" + theme, details.find, "bar")
		details.find.close()
		page.show_view(WorktreeView.View.CHANGES)
	Core.set_diff_mode("text", "unified")
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## Regex (the options with Regex on, a regex's matches, an invalid one),
## then Ctrl+H's replace row, a match replaced and Replace all's toast. The
## draft is discarded after, the bar closed with Regex off.
func _regex_and_replace(session: RepoSession, find: DiffFind, theme: String) -> bool:
	_diff.grab_focus()
	Actions.run_action(&"view.find")
	find.field().set_option("match_case", true)
	find.field().set_option("regex", true)
	find.field().set_text("^L[16]0$")
	if not await _wait(func() -> bool: return find.match_count() == 2 and find.current_index() >= 0):
		return false
	find.field().open_options()
	var button: Button = find.field().options_button()
	await _shot("options-regex-" + theme, find, "", find.field().options_popover(),
			button.get_global_rect().position + Vector2(0, button.size.y + 4))
	find.field().options_popover().hide()
	await _shot("regex-" + theme, find, "bar")
	find.field().set_text("l3(")
	if not await _wait(func() -> bool: return not find.pattern_error().is_empty()):
		return false
	await _shot("invalid-regex-" + theme, find, "bar")
	print("  error line: ", find.pattern_error_label().text)

	_diff.grab_focus()
	Actions.run_action(&"diff.replace")
	find.field().set_text("l3(\\d)")
	find.replace_field().set_text("m3$1")
	if not await _wait(func() -> bool: return find.is_replacing() and find.match_count() == 10):
		return false
	Actions.run_action(&"diff.find_next")
	if not await _wait(func() -> bool: return _diff.find_current.x >= 0):
		return false
	await _shot("replace-row-" + theme, find, "bar")
	# A replaced unchanged line turns into a removed and an added one: the
	# removed line keeps its match, so the count stays at 10.
	find.replace_one()
	if not await _wait(func() -> bool: return _rows_starting("m3") == 1 and _diff.find_current.x >= 0):
		return false
	await _shot("replaced-one-" + theme, find, "bar")
	find.replace_all()
	if not await _wait(func() -> bool: return _rows_starting("m3") == 10):
		return false
	await _shot("replace-all-toast-" + theme, find, "toast")
	session.discard_draft()
	find.field().set_option("regex", false)
	find.field().set_option("match_case", false)
	find.close()
	return await _wait(func() -> bool: return not bool(session.draft_status().get("dirty", false)))


## How many of the diff's rows start with `prefix` (the replaced lines).
func _rows_starting(prefix: String) -> int:
	var n: int = 0
	for row: int in _diff.row_count():
		if _diff.line_text(row).begins_with(prefix):
			n += 1
	return n


func _has_change(page: RepoTab, path: String) -> bool:
	var list: ChangeList = page.changes().list()
	for row: int in list.row_count():
		if list.path_at(row) == path:
			return true
	return false


## Highlights `path` in Changes and waits for its diff.
func _select(changes: ChangesView, session: RepoSession, path: String) -> bool:
	for row: int in changes.list().row_count():
		if changes.list().path_at(row) == path:
			changes.list().select_only(row)
	return await _wait(func() -> bool:
		var info: Dictionary = session.diff_info()
		return String(info.get("path", "")) == path and String(info.get("state", "")) == "ready" \
				and _diff.row_count() > 10)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("find_in_file_screenshots: timed out at shot %d (side by side %s, %s)" % [_step,
					_diff.side_by_side, _diff.find.count_text() if _diff != null and _diff.find != null else "-"])
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window (with `popup` drawn in at `anchor`), then a crop: `bar`, the
## find bar and the rows under it at 2x; `strip`, the minimap's right edge
## at 3x. Prints the count and the current match.
func _shot(file_name: String, find: DiffFind, crop: String, popup: Window = null,
		anchor: Vector2 = Vector2.ZERO) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	if popup != null and popup.visible:
		var shown: Image = popup.get_texture().get_image()
		shown.convert(image.get_format())
		var at: Vector2i = Vector2i(anchor * scale)
		at.x = clampi(at.x, 0, maxi(0, image.get_width() - shown.get_width()))
		at.y = clampi(at.y, 0, maxi(0, image.get_height() - shown.get_height()))
		image.blit_rect(shown, Rect2i(Vector2i.ZERO, shown.get_size()), at)
	elif popup != null:
		printerr("find_in_file_screenshots: %s: the popup did not open" % file_name)
	var stem: String = "%02d-%s" % [_step, file_name]
	_step += 1
	image.save_png(_out.path_join(stem + ".png"))
	if find != null and crop == "bar":
		var bar: Rect2 = find.get_global_rect()
		var view: Rect2 = find.get_parent_control().get_global_rect()
		var area: Rect2 = Rect2(Vector2(bar.position.x - 360, bar.position.y - 8), Vector2(bar.size.x + 376, 220))
		_save_crop(image, area.intersection(view), scale, 2, stem + "-bar.png")
	elif crop == "toast":
		var window: Vector2 = get_viewport().get_visible_rect().size
		_save_crop(image, Rect2(window - Vector2(420, 110), Vector2(420, 110)), scale, 2, stem + "-toast.png")
		for child: Node in get_children():
			if child is Main:
				print("  toast: %s | %s" % [(child as Main).toasts().toast_texts(), (child as Main).toasts().toast_notes()])
	elif find != null and crop == "strip":
		var minimap: DiffMinimap = (find.get_parent() as DiffView).minimap()
		var strip: Rect2 = minimap.strip_rect()
		var origin: Vector2 = minimap.get_global_rect().position
		_save_crop(image, Rect2(origin + strip.position - Vector2(24, 0), strip.size + Vector2(24, 0)),
				scale, 3, stem + "-strip.png")
	var current: Vector4i = _diff.find_current if find == null else (find.get_parent() as DiffView).find_current
	print("SHOT %s | count %s | current row %d side %d cols %d..%d" % [_out.path_join(stem + ".png"),
			find.count_text() if find != null else "-", current.x, current.y, current.z, current.w])


func _save_crop(image: Image, area: Rect2, scale: Vector2, zoom: int, file_name: String) -> void:
	var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale))
	rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if rect.size.x <= 0 or rect.size.y <= 0:
		return
	var part: Image = image.get_region(rect)
	part.resize(part.get_width() * zoom, part.get_height() * zoom, Image.INTERPOLATE_NEAREST)
	part.save_png(_out.path_join(file_name))


static func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


## `l1`..`l100`, one per line, `changed` lines upper-cased.
static func _lines(changed: Array[int]) -> String:
	var out: PackedStringArray = PackedStringArray()
	for n: int in range(1, 101):
		out.append(("L%d" if n in changed else "l%d") % n)
	return "\n".join(out) + "\n"
