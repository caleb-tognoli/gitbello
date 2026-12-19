extends Node
## Saves numbered screenshots of the worktree strip for visual review (not
## part of the smoke run): the strip in both themes, hovered chips with their
## tooltip cards, the hovered worktree icon and the worktree list: open,
## filtered, matching nothing, a hovered footer action and in the light theme
## (Prune shows in its footer when one of the worktrees' folders is missing);
## then the last chip dragged before the first linked one (in flight, with its
## drop bar, then dropped) in each theme, printing the chips' order.
## Usage: godot --path godot res://tests/visual/worktree_row_screenshots.tscn --
##        --repo=<worktree of a throwaway repo with several worktrees> --out=<dir>
## Run with GITBELLO_CONFIG pointing at a scratch config file (the drag saves
## the chips' order there). Read-only on the repository.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	var out: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			out = arg.trim_prefix("--out=")
	if repo.is_empty() or out.is_empty():
		printerr("worktree_row_screenshots: pass -- --repo=<path> --out=<dir>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(out)
	get_tree().root.gui_embed_subwindows = true
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	get_window().size = Vector2i(1280, 720)
	var page: RepoTab = main.open_repo(repo)
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while Time.get_ticks_msec() < deadline:
		var known: bool = page.worktrees().size() > 1
		for wt: Dictionary in page.worktrees():
			if not bool(wt["prunable"]) and int(wt["changed"]) < 0:
				known = false
		if known:
			break
		await get_tree().process_frame
	var strip: WorktreeStrip = page.strip()
	Actions.run_action(&"view.theme_dark")
	await _shot(out, "01-strip-dark")
	var step: int = 2
	for chip: WorktreeChip in strip.chips():
		if chip.selected or chip.texts()["marker"] != "" or chip == strip.chips()[strip.chips().size() - 1]:
			# Past the strip's two lines a chip is scrolled into view first.
			strip.flow().reveal(chip)
			await _hover(chip)
			await _shot(out, "%02d-hover-%s" % [step, String(chip.texts()["name"]).left(20)])
			step += 1
	await _hover(strip.list_button())
	await _shot(out, "%02d-hover-worktree-icon" % step)
	step += 1
	_move_mouse(Vector2(640, 600))
	var list: WorktreeListPopover = strip.all_list()
	_open_list(strip)
	await _shot(out, "%02d-worktree-list" % step)
	step += 1
	# Part of the last branch's name (folder names share the repository's).
	var query: String = String(list.rows()[list.rows().size() - 1]["branch"]).get_file().left(4)
	list.set_filter(query)
	await _shot(out, "%02d-worktree-list-filtered-%s" % [step, query])
	step += 1
	list.set_filter("no such worktree")
	await _shot(out, "%02d-worktree-list-no-match" % step)
	step += 1
	list.set_filter("")
	await _settle()
	# The list is an embedded window: its controls are placed in its own viewport.
	_move_mouse(Vector2(list.position) + list.footer_button(&"worktree.cleanup").get_global_rect().get_center())
	var until: int = Time.get_ticks_msec() + 1500
	while Time.get_ticks_msec() < until:
		await get_tree().process_frame
	await _shot(out, "%02d-worktree-list-hover-cleanup" % step)
	step += 1
	list.hide()
	step = await _drag_shots(strip, out, step, "dark")
	Actions.run_action(&"view.theme_light")
	# Back to the first lines, which the hovers above scrolled away from.
	strip.flow().scroll_vertical = 0
	await _shot(out, "%02d-strip-light" % step)
	step += 1
	_open_list(strip)
	await _shot(out, "%02d-worktree-list-light" % step)
	step += 1
	list.hide()
	step = await _drag_shots(strip, out, step, "light")
	Actions.run_action(&"view.theme_dark")
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## Drags the last chip before the first linked chip with pushed mouse
## events: a shot while it is in flight (the drop bar) and one once dropped.
## Returns the next step.
func _drag_shots(strip: WorktreeStrip, out: String, step: int, theme_name: String) -> int:
	strip.flow().scroll_vertical = 0
	await _settle()
	var chips: Array[WorktreeChip] = strip.chips()
	if chips.size() < 3:
		print("DRAG skipped: fewer than two linked worktrees")
		return step
	print("ORDER before ", _names(strip))
	var dragged: WorktreeChip = chips[chips.size() - 1]
	strip.flow().reveal(dragged)
	await _settle()
	var from: Vector2 = dragged.get_global_rect().get_center()
	# The off-screen window never has the OS mouse over it: say it has, so
	# pushed motion finds the drop targets under it.
	get_tree().root.notify_mouse_entered()
	_move_mouse(from)
	_mouse_button(from, true)
	await _settle()
	var target: Rect2 = strip.chips()[1].get_global_rect()
	var to: Vector2 = Vector2(target.position.x + target.size.x * 0.25, target.get_center().y)
	for i: int in range(1, 13):
		_move_mouse(from.lerp(to, float(i) / 12.0), true, (to - from) / 12.0)
		await get_tree().process_frame
	var data: Variant = get_viewport().gui_get_drag_data()
	print("DRAGGING ", get_viewport().gui_is_dragging(), " ", (data as Dictionary).get("path", "") if data is Dictionary else "")
	# Drop targets get the OS cursor's place, far from this off-screen window:
	# hover and drop where the pointer is drawn, in the chips' own coordinates.
	var local: Vector2 = strip.chips()[1].get_rect().position + strip.chips()[1].size * Vector2(0.25, 0.5)
	strip._can_drop_on_flow(local, data)
	await _shot(out, "%02d-drag-%s" % [step, theme_name])
	print("DROP BAR ", strip.drop_bar())
	strip._drop_on_flow(local, data)
	# Ends the real drag over nothing.
	_move_mouse(Vector2(640, 600), true)
	_mouse_button(Vector2(640, 600), false)
	await get_tree().process_frame
	_move_mouse(Vector2(640, 600))
	await _shot(out, "%02d-dropped-%s" % [step + 1, theme_name])
	print("ORDER after ", _names(strip))
	return step + 2


static func _names(strip: WorktreeStrip) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for chip: WorktreeChip in strip.chips():
		out.append(String(chip.texts()["name"]))
	return out


func _mouse_button(at: Vector2, pressed: bool) -> void:
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = pressed
	if pressed:
		click.button_mask = MOUSE_BUTTON_MASK_LEFT
	click.position = at
	click.global_position = at
	get_viewport().push_input(click, true)


## Opens the worktree list under the icon (embedded here, so in viewport
## coordinates).
func _open_list(strip: WorktreeStrip) -> void:
	strip.list_button().pressed.emit()
	var under: Rect2 = strip.list_button().get_global_rect()
	strip.all_list().position = Vector2i(under.position + Vector2(0.0, under.size.y))


func _hover(control: Control) -> void:
	_move_mouse(Vector2(640, 600))
	await _settle()
	_move_mouse(control.get_global_rect().get_center())
	var until: int = Time.get_ticks_msec() + 1500
	while Time.get_ticks_msec() < until:
		await get_tree().process_frame


func _move_mouse(at: Vector2, held: bool = false, relative: Vector2 = Vector2.ZERO) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.relative = relative
	if held:
		motion.button_mask = MOUSE_BUTTON_MASK_LEFT
	motion.position = at
	motion.global_position = at
	get_viewport().push_input(motion, true)


func _settle() -> void:
	for i: int in 30:
		await get_tree().process_frame


func _shot(dir: String, file_name: String) -> void:
	await _settle()
	var path: String = dir.path_join(file_name + ".png")
	get_viewport().get_texture().get_image().save_png(path)
	print("SHOT ", path)
