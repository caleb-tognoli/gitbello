extends Node
## Numbered screenshots of the chip rows that wrap (`ChipFlow`), each with a
## 2x crop: the worktree strip at full width, narrow on two lines with its
## thin scroll bar, scrolled to a selected last chip, at the minimum window
## width; Ignore rules with more files than three lines hold, then its last
## file chosen; the Shelves band with a branch's shelves wrapped under its
## name and scrolled; then the strip, Ignore rules and Shelves in the light
## theme. Each shot prints the lines, whether they overflow and the scroll.
## Usage: godot --path godot res://tests/visual/chip_flow_screenshots.tscn --
##        --dir=<directory built by tests/visual/chip_flow_prep.sh> --out=<dir>
## Run with GITBELLO_CONFIG pointing at a scratch config file. Read-only on
## the repositories.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 0
var _main: Main = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var dir: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--dir="):
			dir = arg.trim_prefix("--dir=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if dir.is_empty() or _out.is_empty():
		printerr("chip_flow_screenshots: pass -- --dir=<chip_flow_prep.sh dir> --out=<dir>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	get_tree().root.gui_embed_subwindows = true
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	get_window().size = Vector2i(1280, 720)
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		await _strip(dir.path_join("wt"), theme)
		await _ignore(dir.path_join("ignore"), theme)
		await _shelves(dir.path_join("shelves"), theme)
	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


func _strip(repo: String, theme: String) -> void:
	get_window().size = Vector2i(1280, 720)
	var page: RepoTab = _main.open_repo(repo)
	await _wait(func() -> bool: return page.worktrees().size() >= 29)
	var strip: WorktreeStrip = page.strip()
	var flow: ChipFlow = strip.flow()
	if theme == "dark":
		await _shot("strip-wide", strip, _describe.bind(flow))
	get_window().size = Vector2i(900, 720)
	await _shot("strip-narrow-%s" % theme, strip, _describe.bind(flow))
	if theme == "light":
		_close_tabs()
		return
	var chips: Array[WorktreeChip] = strip.chips()
	strip.worktree_chosen.emit(chips[chips.size() - 1].path())
	await _wait(func() -> bool: return chips[chips.size() - 1].selected)
	await _shot("strip-last-selected", strip, _describe.bind(flow))
	get_window().size = get_window().min_size
	await _shot("strip-minimum-width", strip, func() -> String: return "window %s, %s" % [get_window().size, _describe(flow)])
	get_window().size = Vector2i(1280, 720)
	_close_tabs()


func _ignore(repo: String, theme: String) -> void:
	var page: RepoTab = _main.open_repo(repo)
	await _wait(func() -> bool: return page.session.is_ready())
	await _settle()
	Actions.run_action(&"repo.ignore_rules")
	var dialog: IgnoreRulesDialog = _main.ignore_rules_dialog()
	await _wait(func() -> bool: return dialog.sources().size() >= 12 and not dialog.loading())
	dialog.size = Vector2i(700, 460)
	dialog.position = Vector2i(40, 40)
	var flow: ChipFlow = dialog.chip_row()
	await _shot("ignore-%s" % theme, flow, _describe.bind(flow))
	if theme == "dark":
		dialog.select_source(dialog.sources().size() - 1)
		await _shot("ignore-last-chosen", flow, _describe.bind(flow))
	dialog.hide()
	_close_tabs()


func _shelves(repo: String, theme: String) -> void:
	var page: RepoTab = _main.open_repo(repo)
	var session: RepoSession = page.session
	await _wait(func() -> bool: return session.is_ready() and session.shelves().size() >= 24)
	page.show_view(WorktreeView.View.SHELVES)
	var band: ShelfBand = page.changes().shelf_band()
	await _wait(func() -> bool: return band.row_branches().size() >= 2)
	band.focus_band()
	var scroll: ScrollContainer = band.rows_scroll()
	await _shot("shelves-%s" % theme, scroll, _describe_band.bind(band))
	if theme == "dark":
		band.select_shelf(String(band.chips("topic")[0].oid()))
		band.reveal_selection()
		await _shot("shelves-topic-selected", scroll, _describe_band.bind(band))
	_close_tabs()


func _describe(flow: ChipFlow) -> String:
	return "%d lines, overflows %s, scrolled %d, bar %s" % [flow.line_count(), flow.overflows(),
			flow.scroll_vertical, flow.get_v_scroll_bar().visible]


func _describe_band(band: ShelfBand) -> String:
	var lines: PackedStringArray = PackedStringArray()
	for branch: String in band.row_branches():
		var chips: Array[ShelfChip] = band.chips(branch)
		var flow: ChipFlow = chips[0].get_parent().get_parent() as ChipFlow
		lines.append("%s: %d shelves on %d lines" % [branch, chips.size(), flow.line_count()])
	var scroll: ScrollContainer = band.rows_scroll()
	lines.append("band %.0f px, scrolled %d, selected %s" % [scroll.size.y, scroll.scroll_vertical,
			band.selected_shelf().get("name", "")])
	return "; ".join(lines)


func _close_tabs() -> void:
	while _main.tab_count() > 0:
		_main.close_tab(0)


func _wait(done: Callable) -> void:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while Time.get_ticks_msec() < deadline and not bool(done.call()):
		await get_tree().process_frame
	if not bool(done.call()):
		printerr("chip_flow_screenshots: timed out")


func _settle() -> void:
	for i: int in 30:
		await get_tree().process_frame


## Saves the window and a 2x crop around `area` (from the window's left
## edge to its right, 24 px above and below it), and prints what `describe`
## says once the window has settled.
func _shot(file_name: String, area: Control, describe: Callable) -> void:
	await _settle()
	_step += 1
	var image: Image = get_viewport().get_texture().get_image()
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	image.save_png(path)
	print("SHOT ", path, "  ", String(describe.call()))
	var rect: Rect2 = area.get_global_rect()
	var top: int = maxi(0, int(rect.position.y) - 24)
	var bottom: int = mini(image.get_height(), int(rect.end.y) + 24)
	var left: int = maxi(0, int(rect.position.x) - 24)
	var right: int = mini(image.get_width(), int(rect.end.x) + 24)
	var crop: Image = image.get_region(Rect2i(left, top, right - left, bottom - top))
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	var crop_path: String = _out.path_join("%02d-%s-crop.png" % [_step, file_name])
	crop.save_png(crop_path)
	print("SHOT ", crop_path)
