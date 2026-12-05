extends Node
## The diff header's mode picker, in numbered shots per theme: a
## modified file unified and side by side (two modes), then the untracked
## file, a deleted file and a file added in a commit (one mode: no picker),
## each with a 2x crop of the header's right end, and the modified file's
## diff options (Show whitespace changes greyed with its reason). With
## --whitespace-repo=<the CLI's whitespace fixture>, then hiding whitespace
## on History's diffs: the re-indent shown and hidden (the options popover
## and its badge each time), the whitespace-only card, Show changes and
## the renamed file's card; each options shot prints the chips. Pass
## --repo=<CLI fixture repo> --out=<directory> and set GITBELLO_CONFIG to a
## scratch config before launching windowed. It deletes README.md from the
## repo's working tree and saves the text mode and the whitespace setting:
## throwaway fixtures only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
## Width of the header's right end in the crops, in pixels.
const CROP_WIDTH: int = 420

var _out: String = ""
var _step: int = 1


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	var whitespace_repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--whitespace-repo="):
			whitespace_repo = arg.trim_prefix("--whitespace-repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty():
		printerr("diff_modes_screenshots: pass --repo=<fixture> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	DirAccess.remove_absolute(repo.path_join("README.md"))
	Core.set_diff_mode("text", "unified")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.change_count() >= 3):
		return
	var changes: ChangesView = page.changes()
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		page.show_view(WorktreeView.View.CHANGES)
		if not await _select(changes, session, "app.txt"):
			return
		await _shot("modified-unified-" + theme, changes.diff_panel())
		await _options_shot("modified-options-" + theme, changes.diff_panel())
		Actions.run_action(&"diff.cycle_mode")
		await _shot("modified-split-" + theme, changes.diff_panel())
		for entry: Array in [["notes.txt", "untracked"], ["README.md", "deleted"]]:
			if not await _select(changes, session, entry[0]):
				return
			await _shot("%s-no-picker-%s" % [entry[1], theme], changes.diff_panel())
		page.show_view(WorktreeView.View.HISTORY)
		var commits: CommitList = page.history().commit_list()
		if not await _wait(func() -> bool: return commits.row_count() >= 2):
			return
		commits.select_only(commits.row_count() - 2)
		var added_shown: Callable = func() -> bool:
			var info: Dictionary = session.commit_diff_info()
			return String(info.get("code", "")) == "A" and String(info.get("state", "")) == "ready"
		if not await _wait(added_shown):
			return
		await _shot("history-added-no-picker-" + theme, page.history().details().diff_panel())
		commits.select_only(0)
		if not await _wait(func() -> bool: return page.history().details().diff_panel().picker_visible()):
			return
		await _shot("history-modified-split-" + theme, page.history().details().diff_panel())
		Actions.run_action(&"diff.cycle_mode")
	Core.set_diff_mode("text", "unified")
	if not whitespace_repo.is_empty() and not await _whitespace_shots(main, whitespace_repo):
		return
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## Ignore whitespace on History's diffs of the whitespace fixture's last
## commit, dark then light.
func _whitespace_shots(main: Main, repo: String) -> bool:
	Core.set_diff_ignore_whitespace(false)
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	var panel: DiffPanel = details.diff_panel()
	var commits: CommitList = page.history().commit_list()
	if not await _wait(func() -> bool: return commits.row_count() == 2):
		return false
	commits.select_only(0)
	if not await _wait(func() -> bool: return details.file_list().row_count() == 4):
		return false
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		Core.set_diff_ignore_whitespace(false)
		if not await _select_commit_file(details, session, "src/app.rs", false):
			return false
		await _shot("whitespace-shown-" + theme, panel)
		await _options_shot("whitespace-shown-options-" + theme, panel)
		# Off from the popover's chip, as a click does.
		var chip: ToggleChip = panel.options_popover().control(DiffPanel.OPTION_WHITESPACE) as ToggleChip
		chip.button_pressed = false
		if not await _select_commit_file(details, session, "src/app.rs", true):
			return false
		await _shot("whitespace-hidden-" + theme, panel)
		await _options_shot("whitespace-hidden-options-" + theme, panel)
		if not await _select_commit_file(details, session, "added.txt", true):
			return false
		await _options_shot("whitespace-added-options-" + theme, panel)
		# Show changes holds for the session, so each theme takes its own
		# file: style.css in dark (then the rename's card), notes.txt in
		# light (then style.css, still shown).
		var card_file: String = "style.css" if theme == "dark" else "notes.txt"
		if not await _select_commit_file(details, session, card_file, true):
			return false
		print("CARD ", panel.message_text(), " ", panel.card_buttons())
		await _shot("whitespace-only-card-" + theme, panel)
		panel.card_action.emit("show_whitespace")
		if not await _select_commit_file(details, session, card_file, false):
			return false
		await _shot("whitespace-only-shown-" + theme, panel)
		if theme == "dark":
			if not await _select_commit_file(details, session, "notes.txt", true):
				return false
			await _shot("whitespace-rename-card-" + theme, panel)
		else:
			if not await _select_commit_file(details, session, "style.css", false):
				return false
			await _shot("whitespace-still-shown-" + theme, panel)
	Core.set_diff_ignore_whitespace(false)
	return true


## Highlights `path` in History's commit files and waits for its diff with
## whitespace `hidden` or not.
func _select_commit_file(details: CommitDetails, session: RepoSession, path: String, hidden: bool) -> bool:
	var list: CommitFileList = details.file_list()
	for row: int in list.row_count():
		if list.path_at(row) == path:
			list.select_only(row)
	return await _wait(func() -> bool:
		var info: Dictionary = session.commit_diff_info()
		return String(info.get("path", "")) == path and String(info.get("state", "")) == "ready" \
				and bool(info.get("whitespace_hidden", false)) == hidden)


## Highlights `path` in Changes and waits for its diff.
func _select(changes: ChangesView, session: RepoSession, path: String) -> bool:
	var index: int = -1
	for row: int in changes.list().row_count():
		if changes.list().path_at(row) == path:
			index = row
	if index < 0:
		printerr("diff_modes_screenshots: %s is not in Changes" % path)
		get_tree().quit(1)
		return false
	changes.list().select_only(index)
	return await _wait(func() -> bool:
		var info: Dictionary = session.diff_info()
		return String(info.get("path", "")) == path and String(info.get("state", "")) == "ready")


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("diff_modes_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window with `panel`'s diff options open under their button (drawn
## in: the OS moves popups of the off-screen window), then a 2x crop of the
## header's right end with the popover; prints the chips and the badge.
func _options_shot(file_name: String, panel: DiffPanel) -> void:
	var popover: OptionsPopover = panel.options_popover()
	panel.options_button().pressed.emit()
	for id: String in popover.ids():
		var chip: ToggleChip = popover.control(id) as ToggleChip
		print("CHIP %s: %s%s | %s" % [chip.text, "on" if chip.button_pressed else "off",
				", greyed" if chip.disabled else "", chip.tooltip_text.replace("\n", " | ")])
	print("BADGE ", panel.options_badge().count)
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var button: Rect2 = panel.options_button().get_global_rect()
	var at: Vector2i = Vector2i(0, 0)
	if popover.visible:
		var menu: Image = popover.get_texture().get_image()
		menu.convert(image.get_format())
		at = Vector2i(Vector2(button.end.x * scale.x - menu.get_width(), button.end.y * scale.y + 2.0))
		at.x = clampi(at.x, 0, maxi(0, image.get_width() - menu.get_width()))
		at.y = clampi(at.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), at)
		var crop_rect: Rect2i = Rect2i(Vector2i(int((button.end.x - CROP_WIDTH) * scale.x), int(button.position.y * scale.y) - 8),
				Vector2i(int(CROP_WIDTH * scale.x), at.y + menu.get_height() + 8 - int(button.position.y * scale.y) + 8))
		crop_rect = crop_rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
		var crop: Image = image.get_region(crop_rect)
		crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
		var stem: String = "%02d-%s" % [_step, file_name]
		crop.save_png(_out.path_join(stem + "-2x.png"))
	else:
		printerr("diff_modes_screenshots: %s: the options did not open" % file_name)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	popover.hide()
	print("SHOT ", path)


## The window, then a 2x crop of `panel`'s header's right end.
func _shot(file_name: String, panel: DiffPanel) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = "%02d-%s" % [_step, file_name]
	_step += 1
	image.save_png(_out.path_join(stem + ".png"))
	var header: Rect2 = (panel.get_child(0) as Control).get_global_rect()
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var rect: Rect2i = Rect2i(Rect2(Vector2(header.end.x - CROP_WIDTH, header.position.y) * scale,
			Vector2(CROP_WIDTH, header.size.y) * scale))
	rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	var crop: Image = image.get_region(rect)
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(stem + "-header.png"))
	print("SHOT ", _out.path_join(stem + ".png"))
