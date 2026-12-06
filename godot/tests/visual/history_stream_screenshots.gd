extends Node
## History's All files mode in numbered shots, dark then light: one file
## with the files header's toggle (2x crop of the header rows), All files at
## the top (2x crop: the files header and the first card's header level),
## collapsed cards, a sticky header mid-card and
## pushed up by the next card (2x crops of the top), the Folded group row
## closed and open, an image card, a Markdown card in Preview, side by side,
## Find across files (the bar and its count with 2x crops, a step into
## another file and into a collapsed card), F7 crossing from one file's last
## change into the next file's first, the strip (3x crops: notches, change
## marks, Find marks and, on a 60-file commit, estimates for cards not
## loaded yet), a card header's menu and the files header's menu (drawn
## in), then the minimum window width; the light theme repeats the top, the
## sticky header, the group, the image, the preview, side by side, Find, F7
## and the strip. Each shot prints the top entry, the selected file and the
## cards on screen (with their width), and Find's count and current match.
## Builds its repository in `<work>` (throwaway); it saves All files mode
## and the text and Markdown modes, so launch with `GITBELLO_CONFIG` set to
## a scratch file.
##
##   --work=<empty dir> --out=<dir>

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 0
var _anchor: Vector2 = Vector2.ZERO
var _details: CommitDetails = null
var _stream: DiffStream = null
var _session: RepoSession = null
var _head: String = ""
var _many: String = ""


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("history_stream_screenshots: pass --work=<empty dir> --out=<dir> with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = work.path_join("stream")
	_build_repo(repo)
	Core.set_history_all_files(false)
	Core.set_diff_mode("text", "unified")
	Core.set_diff_mode("markdown", "unified")
	get_window().size = Vector2i(1500, 900)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	Actions.run_action(&"view.theme_dark")
	var page: RepoTab = main.open_repo(repo)
	_session = page.session
	if not await _wait(func() -> bool: return _session.is_ready()):
		return
	var groups: Array[Dictionary] = [{"name": "Lockfiles", "patterns": PackedStringArray(["*.lock"]), "on": true}]
	_session.set_global_folded(groups)
	page.show_view(WorktreeView.View.HISTORY)
	_details = page.history().details()
	_stream = _details.stream()
	_head = _git(repo, ["rev-parse", "HEAD"])
	_many = _git(repo, ["rev-parse", "HEAD~1"])
	_details.show_commit(_head)
	if not await _wait(func() -> bool: return _details.file_list().row_count() > 5):
		return
	await _shot("one-file-toggle-off", true)

	Actions.run_action(&"history.all_files")
	if not await _wait(func() -> bool: return _stream.entry_count() > 5 and _top_ready()):
		return
	await _shot("all-files-top", true)
	print("  toggle tooltip: %s" % _details.all_files_button().tooltip_text.replace("\n", " | "))

	# Collapsed cards.
	var gen: int = _session.stream_generation()
	for path: String in ["src/app.gd", "src/config.gd"]:
		_session.set_stream_collapsed(gen, _stream.file_of_path(path), true)
	if not await _wait(func() -> bool: return _collapsed("src/config.gd")):
		return
	_stream.scroll_to_entry(_entry("src/app.gd") - 1)
	await _shot("collapsed-cards")
	for path: String in ["src/app.gd", "src/config.gd"]:
		_session.set_stream_collapsed(gen, _stream.file_of_path(path), false)
	if not await _wait(func() -> bool: return not _collapsed("src/config.gd")):
		return

	await _sticky_shots("")
	await _group_shots("")
	await _image_shot("")
	await _preview_shot("")
	await _split_shot("")
	await _find_shots("")
	await _f7_shots("")
	await _strip_shots("")

	# Menus: a card header's (the file's) and the files header's.
	var card: DiffPanel = _stream.shown_panels()[0]
	_anchor = card.header_panel().global_position + Vector2(120.0, card.header_height())
	card.header_menu_requested.emit(card.header_panel().get_screen_position() + Vector2(120.0, card.header_height()))
	await _popup_shot(_details.file_menu(), "card-header-menu")
	_details.file_menu().hide()
	var header: ListHeader = _details.files_header()
	_anchor = header.global_position + Vector2(40.0, header.size.y)
	_details.files_header_menu().open(Menus.commit_files_header(), header.get_screen_position() + Vector2(40.0, header.size.y))
	await _popup_shot(_details.files_header_menu(), "files-header-menu")
	_details.files_header_menu().hide()

	# The minimum window width.
	get_window().size = Vector2i(get_window().min_size.x, 860)
	_stream.scroll_to_entry(0)
	await _shot("minimum-width", true)
	Actions.run_action(&"history.all_files")
	await _shot("minimum-width-one-file", true)
	Actions.run_action(&"history.all_files")
	await _wait(func() -> bool: return _top_ready())
	get_window().size = Vector2i(1500, 900)

	Actions.run_action(&"view.theme_light")
	_stream.scroll_to_entry(0)
	await _shot("light-all-files-top", true)
	await _sticky_shots("light-")
	await _group_shots("light-")
	await _image_shot("light-")
	await _preview_shot("light-")
	await _split_shot("light-")
	await _find_shots("light-")
	await _f7_shots("light-")
	await _strip_shots("light-")

	Actions.run_action(&"history.all_files")
	_session.set_global_folded([] as Array[Dictionary])
	print("history_stream_screenshots: %d shots, pool %s" % [_step, _stream.panel_stats()])
	get_tree().quit(0)


## Mid-card (its header pinned at the top), then at its end (pushed up).
func _sticky_shots(prefix: String) -> void:
	var index: int = _entry("src/long.gd")
	_select("src/long.gd")
	await _wait(func() -> bool: return _ready_entry(index))
	_stream.set_scroll_offset(_stream.entry_top(index) + _stream.entry_height(index) * 0.4)
	await _shot(prefix + "sticky-header-mid-card", true)
	var header: float = _stream.shown_panels()[0].header_height()
	# README's end (long.gd is too near the stream's end to scroll past).
	var readme: int = _entry("README.md")
	_stream.set_scroll_offset(_stream.entry_top(readme + 1) - header * 0.5)
	await _shot(prefix + "header-pushed-up", true)


func _group_shots(prefix: String) -> void:
	var group: int = _stream.group_entry("Lockfiles")
	_stream.set_scroll_offset(maxf(0.0, _stream.entry_top(group) - 160.0))
	await _shot(prefix + "group-closed")
	_stream.click_group(group)
	await _wait(func() -> bool: return _stream.file_of_path("Cargo.lock") >= 0)
	_stream.set_scroll_offset(maxf(0.0, _stream.entry_top(_stream.group_entry("Lockfiles")) - 160.0))
	await _shot(prefix + "group-open")
	_stream.click_group(_stream.group_entry("Lockfiles"))
	await _wait(func() -> bool: return _stream.file_of_path("Cargo.lock") == -1)


func _image_shot(prefix: String) -> void:
	_select("assets/logo.png")
	var index: int = _entry("assets/logo.png")
	await _wait(func() -> bool: return _ready_entry(index))
	await _shot(prefix + "image-card")


func _preview_shot(prefix: String) -> void:
	_select("README.md")
	var index: int = _entry("README.md")
	await _wait(func() -> bool: return _ready_entry(index) and _stream.panel_of_entry(index) != null)
	_stream.panel_of_entry(index).choose_mode("preview")
	await _settle()
	_stream.scroll_to_entry(index)
	await _shot(prefix + "markdown-preview-card")
	_stream.panel_of_entry(index).choose_mode("unified")


func _split_shot(prefix: String) -> void:
	_select("src/app.gd")
	var index: int = _entry("src/app.gd")
	await _wait(func() -> bool: return _ready_entry(index) and _stream.panel_of_entry(index) != null)
	_stream.panel_of_entry(index).choose_mode("split")
	await _settle()
	_stream.scroll_to_entry(index)
	await _shot(prefix + "side-by-side", true)
	_stream.panel_of_entry(index).choose_mode("unified")


## Find across files: the bar from the top card, a step into another file,
## one into a collapsed card (src/player.gd), and the strip's Find marks.
func _find_shots(prefix: String) -> void:
	_session.set_stream_collapsed(_session.stream_generation(), _stream.file_of_path("src/player.gd"), true)
	await _wait(func() -> bool: return _collapsed("src/player.gd"))
	_stream.scroll_to_entry(0)
	await _wait(func() -> bool: return _top_ready())
	await _settle()
	_stream.shown_panels()[0].view().grab_focus()
	Actions.run_action(&"diff.find")
	var bar: StreamFind = _stream.find_bar()
	bar.field().set_text("Tuned")
	if not await _wait(func() -> bool: return bar.count_text().begins_with("1/") and not bar.count_text().ends_with("+")):
		return
	await _find_shot(prefix + "find-across-files")
	var first: int = bar.current_file()
	for i: int in 20:
		if bar.current_file() != first:
			break
		Actions.run_action(&"diff.find_next")
		await _wait(func() -> bool: return not _stream.has_pending())
		await _settle()
	await _find_shot(prefix + "find-step-into-next-file")
	var player: int = _stream.file_of_path("src/player.gd")
	for i: int in 20:
		if bar.current_file() == player:
			break
		Actions.run_action(&"diff.find_next")
		await _wait(func() -> bool: return not _stream.has_pending())
		await _settle()
	await _find_shot(prefix + "find-step-into-collapsed-card")
	bar.close()
	await _settle()


## F7 from the last change of src/app.gd into the next file's first: steps
## through app.gd's blocks until F7 crosses, back one (Shift+F7), then on.
func _f7_shots(prefix: String) -> void:
	_select("src/app.gd")
	var index: int = _entry("src/app.gd")
	await _wait(func() -> bool: return _ready_entry(index))
	await _settle()
	get_viewport().gui_release_focus()
	var app: int = _stream.file_of_path("src/app.gd")
	var crossed: bool = false
	for i: int in 12:
		var before: Dictionary = _stream.last_change_stop().duplicate()
		Actions.run_action(&"diff.next_change")
		await _wait(func() -> bool: return _stream.last_change_stop() != before and not _stream.has_pending())
		var file: int = int(_stream.last_change_stop().get("file", -1))
		if file == app:
			crossed = true
		elif crossed:
			break
	var after: Dictionary = _stream.last_change_stop().duplicate()
	Actions.run_action(&"diff.previous_change")
	await _wait(func() -> bool: return _stream.last_change_stop() != after and not _stream.has_pending())
	await _shot(prefix + "f7-last-change-in-file")
	print("  F7 stop: %s" % _stop_text())
	var last: Dictionary = _stream.last_change_stop().duplicate()
	Actions.run_action(&"diff.next_change")
	await _wait(func() -> bool: return _stream.last_change_stop() != last and not _stream.has_pending())
	await _shot(prefix + "f7-into-next-file")
	print("  F7 stop: %s" % _stop_text())


func _stop_text() -> String:
	var stop: Dictionary = _stream.last_change_stop()
	var path: String = String(_stream.entry(_stream.entry_of_file(int(stop.get("file", -1)))).get("path", ""))
	return "%s row %d block %d" % [path, int(stop.get("row", -1)), int(stop.get("block", -1))]


## The strip: this commit's (notches, marks, Find marks with the current
## one), then the 60-file commit's at its top (estimates for the cards not
## loaded yet) and once scrolled to its end.
func _strip_shots(prefix: String) -> void:
	_stream.scroll_to_entry(0)
	await _wait(func() -> bool: return _top_ready())
	_stream.shown_panels()[0].view().grab_focus()
	Actions.run_action(&"diff.find")
	var bar: StreamFind = _stream.find_bar()
	bar.field().set_text("Tuned")
	await _wait(func() -> bool: return bar.count_text().begins_with("1/") and not bar.count_text().ends_with("+"))
	Actions.run_action(&"diff.find_next")
	await _wait(func() -> bool: return not _stream.has_pending())
	await _strip_shot(prefix + "strip-marks-find")
	bar.close()
	_details.show_commit(_many)
	await _wait(func() -> bool: return _stream.file_of_path("gen/f59.gd") >= 0 and _top_ready())
	await _strip_shot(prefix + "strip-many-files-estimates")
	_stream.set_scroll_offset(_stream.max_scroll_offset())
	await _wait(func() -> bool: return _ready_entry(_entry("gen/f59.gd")))
	await _strip_shot(prefix + "strip-many-files-scrolled")
	_details.show_commit(_head)
	await _wait(func() -> bool: return _stream.file_of_path("src/app.gd") >= 0 and _top_ready())


func _find_shot(shot_name: String) -> void:
	await _shot(shot_name)
	var bar: StreamFind = _stream.find_bar()
	var image: Image = get_viewport().get_texture().get_image()
	var area: Rect2 = bar.get_global_rect().grow(16.0)
	area.size.x += _stream.strip().size.x + 16.0
	_crop(image, area, 2, "%02d-%s-bar.png" % [_step, shot_name])
	_crop(image, _strip_area(), 3, "%02d-%s-strip.png" % [_step, shot_name])
	print("  find: %s current=%s %s tooltip=%s" % [bar.count_text(), String(_stream.entry(_stream.entry_of_file(bar.current_file())).get("path", "")),
			bar.current_match(), bar.count_tooltip()])


func _strip_shot(shot_name: String) -> void:
	await _shot(shot_name)
	var image: Image = get_viewport().get_texture().get_image()
	_crop(image, _strip_area(), 3, "%02d-%s-strip.png" % [_step, shot_name])
	var marks: Dictionary = _stream.strip().marks()
	print("  strip: %d notches, %d estimates, %d buckets marked, %d find" % [(marks["notches"] as PackedFloat32Array).size(),
			(marks["estimates"] as Array).size(), (marks["flags"] as PackedByteArray).size() - (marks["flags"] as PackedByteArray).count(0),
			(marks["found"] as PackedByteArray).count(1)])


## The strip and the cards' right edge beside it.
func _strip_area() -> Rect2:
	var strip: Rect2 = _stream.strip().get_global_rect()
	return Rect2(strip.position.x - 48.0, strip.position.y, strip.size.x + 48.0, strip.size.y)


## Selects `path` in the file list (its card comes to the top).
func _select(path: String) -> void:
	_details.file_list().select_only(_session.commit_file_index(path))


func _entry(path: String) -> int:
	return _stream.entry_of_file(_stream.file_of_path(path))


func _ready_entry(index: int) -> bool:
	return String(_stream.entry(index).get("state", "")) == "ready"


func _top_ready() -> bool:
	return _ready_entry(_stream.top_entry())


func _collapsed(path: String) -> bool:
	return bool(_stream.entry(_entry(path)).get("collapsed", false))


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("history_stream_screenshots: timed out after shot %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _settle() -> void:
	for frame: int in 30:
		await get_tree().process_frame


## The window and, with `crop`, a 2x crop of the header rows: the files
## header and the diff's (or the top card's) header.
func _shot(shot_name: String, crop: bool = false) -> void:
	await _settle()
	var image: Image = get_viewport().get_texture().get_image()
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, shot_name])
	image.save_png(path)
	if crop:
		var header: Rect2 = _details.files_header().get_global_rect()
		var area: Rect2 = Rect2(_details.global_position.x, header.position.y - 4.0, _details.size.x, header.size.y + 60.0)
		_crop(image, area, 2, "%02d-%s-crop.png" % [_step, shot_name])
	_print_state(path)


func _crop(image: Image, area: Rect2, scale: int, file_name: String) -> void:
	var rect: Rect2i = Rect2i(area).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if rect.size.x <= 0 or rect.size.y <= 0:
		return
	var crop: Image = image.get_region(rect)
	crop.resize(rect.size.x * scale, rect.size.y * scale, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(file_name))


func _print_state(path: String) -> void:
	var list: CommitFileList = _details.file_list()
	print("SHOT %s all_files=%s top=%d selected=%s" % [path, _details.all_files(), _stream.top_entry(),
			list.path_at(list.cursor) if list.cursor >= 0 else "-"])
	if not _details.all_files():
		return
	for panel: DiffPanel in _stream.shown_panels():
		var index: int = _stream.entry_of_file(_stream.file_of(panel))
		var data: Dictionary = _stream.entry(index)
		print("  card %s y=%.0f w=%.0f h=%.0f card=%.0f%s mode=%s" % [String(data.get("path", "")), panel.position.y,
				panel.size.x, panel.size.y, _stream.entry_height(index), " collapsed" if bool(data.get("collapsed", false)) else "",
				panel.mode()])


## The window with `popup` (a separate window) drawn in at `_anchor`.
func _popup_shot(popup: Window, shot_name: String) -> void:
	await _settle()
	var image: Image = get_viewport().get_texture().get_image()
	if popup.visible:
		var top: Image = popup.get_texture().get_image()
		top.convert(image.get_format())
		var at: Vector2i = Vector2i(clampi(int(_anchor.x), 0, maxi(0, image.get_width() - top.get_width())),
				clampi(int(_anchor.y), 0, maxi(0, image.get_height() - top.get_height())))
		image.blit_rect(top, Rect2i(Vector2i.ZERO, top.get_size()), at)
		if popup is ActionMenu:
			print("  items: %s" % [(popup as ActionMenu).labels(true)])
	else:
		printerr("history_stream_screenshots: %s: the popup did not open" % shot_name)
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, shot_name])
	image.save_png(path)
	print("SHOT ", path)


## A commit changing Godot scripts (one long), a Markdown file, an image,
## a few more files and two lockfiles (folded).
func _build_repo(repo: String) -> void:
	for dir: String in ["src", "assets", "docs", "web"]:
		DirAccess.make_dir_recursive_absolute(repo.path_join(dir))
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, "src/app.gd", _script("App", 40, -1))
	_write(repo, "src/config.gd", _script("Config", 30, -1))
	_write(repo, "src/long.gd", _script("Long", 400, -1))
	_write(repo, "src/player.gd", _script("Player", 60, -1))
	_write(repo, "docs/notes.txt", "Notes\n\nFirst.\nSecond.\n")
	_write(repo, "README.md", "# Stream\n\nA small game.\n\n## Build\n\nRun `make`.\n\n## Play\n\nPress Space.\n")
	_png(repo.path_join("assets/logo.png"), 160, 120, Color(0.2, 0.4, 0.8))
	DirAccess.make_dir_recursive_absolute(repo.path_join("gen"))
	for i: int in 60:
		_write(repo, "gen/f%02d.gd" % i, _script("Gen%d" % i, 30 + (i % 7) * 10, -1))
	_git(repo, ["add", "."])
	_commit(repo, "Start the game")
	# A commit editing 60 scripts, for the strip on many files.
	for i: int in 60:
		_write(repo, "gen/f%02d.gd" % i, _script("Gen%d" % i, 30 + (i % 7) * 10, 5 + i % 11))
	_git(repo, ["add", "-A"])
	_commit(repo, "Tune sixty generated scripts")
	_write(repo, "src/app.gd", _script("App", 40, 12))
	_write(repo, "src/config.gd", _script("Config", 30, 4))
	_write(repo, "src/long.gd", _script("Long", 400, 20, 300))
	_write(repo, "src/player.gd", _script("Player", 60, 30))
	_write(repo, "docs/notes.txt", "Notes\n\nFirst.\nSecond, longer.\nThird.\n")
	_write(repo, "README.md",
			"# Stream\n\nA small game with **cards**.\n\n## Build\n\nRun `make all`.\n\n## Play\n\nPress Space to jump.\n")
	var image: Image = Image.create_empty(160, 120, false, Image.FORMAT_RGBA8)
	image.fill(Color(0.2, 0.4, 0.8))
	image.fill_rect(Rect2i(40, 30, 80, 60), Color(0.95, 0.7, 0.2))
	image.save_png(repo.path_join("assets/logo.png"))
	_write(repo, "Cargo.lock", "# lock\nversion = 3\n")
	_write(repo, "web/yarn.lock", "# yarn lock\n")
	_git(repo, ["add", "-A"])
	_commit(repo, "Cards for every file")


## A GDScript file `count` functions long; functions from `changed` (and
## `also`) on get another line.
static func _script(class_title: String, count: int, changed: int, also: int = -1) -> String:
	var out: PackedStringArray = PackedStringArray(["class_name %s" % class_title, "extends Node", ""])
	for i: int in count:
		out.append("func step_%d(delta: float) -> float:" % i)
		var edited: bool = (changed >= 0 and i >= changed and i < changed + 3) or (also >= 0 and i >= also and i < also + 2)
		out.append("\treturn delta * %d.0%s" % [i, " + 1.0" if edited else ""])
		if edited:
			out.append("\t# Tuned in this commit.")
		out.append("")
	return "\n".join(out)


static func _write(repo: String, path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(repo.path_join(path), FileAccess.WRITE)
	file.store_string(text)


static func _png(path: String, width: int, height: int, color: Color) -> void:
	var image: Image = Image.create_empty(width, height, false, Image.FORMAT_RGBA8)
	image.fill(color)
	image.save_png(path)


static func _commit(repo: String, message: String) -> void:
	_git(repo, ["-c", "user.name=Visual", "-c", "user.email=visual@example.com", "commit", "-q", "-m", message])


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
