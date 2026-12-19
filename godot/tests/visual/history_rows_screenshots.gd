extends Node
## Read-only capture of the history rows: two-line rows in the dark and
## light themes, a selected row with co-authors, the details of the commit with the most
## refs (and the popover of a counted chip there when they fold), a row's
## refs popover, that popover with a ref's menu open over it, with the keys
## on one row and the mouse over another, and in the light theme,
## compact rows in both themes, and two-line
## rows at the minimum window width. With --search=<part of a ref name
## folded into a counted chip>, also History searched for it (the counted
## chip's count marked) and that chip's popover marking the name. Each
## popover shot prints its rows. Pass --repo=<throwaway repo with
## co-authored commits, branches and tags> --out=<directory> and set
## GITBELLO_CONFIG to a scratch config before launching windowed.
## --row-heights=46,48,… captures only the two-line rows at each height, in
## both themes (`rows-<height>-<theme>.png`), to compare row paddings.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000


func _ready() -> void:
	var repo: String = ""
	var out: String = ""
	var heights: PackedInt32Array = PackedInt32Array()
	var search: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--search="):
			search = arg.trim_prefix("--search=")
		elif arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			out = arg.trim_prefix("--out=")
		elif arg.begins_with("--row-heights="):
			for value: String in arg.trim_prefix("--row-heights=").split(",", false):
				heights.append(value.to_int())
	if repo.is_empty() or out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("history_rows_screenshots: pass --repo=<repo> --out=<directory> with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(out)
	Core.set_history_compact(false)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	page.show_view(WorktreeView.View.HISTORY)
	var history: HistoryView = page.history()
	var list: CommitList = history.commit_list()
	if not await _wait(func() -> bool: return page.session.is_ready() and list.row_count() > 3 \
			and bool(page.session.history_info().get("ready", false))):
		return
	history.set_all_branches(true)
	if not await _wait(func() -> bool: return list.row_count() > 3):
		return
	if not heights.is_empty():
		for mode: String in ["dark", "light"]:
			Actions.run_action(StringName("view.theme_" + mode))
			for height: int in heights:
				# The list's own theme wins over the app's for this one item
				# (an override would not reach the CommitList theme type).
				var own: Theme = Theme.new()
				own.set_constant(&"two_line_row_height", CommitList.LIST_THEME_TYPE, height)
				list.theme = own
				await _shot(out, "rows-%d-%s" % [height, mode])
		list.theme = null
		while main.tab_count() > 0:
			main.close_tab(0)
		get_tree().quit(0)
		return
	var step: int = 1
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		await _shot(out, "%02d-two-line-%s" % [step, mode])
		step += 1
	Actions.run_action(&"view.theme_dark")
	# The first commit with co-authors.
	for row: int in list.row_count():
		if not (list.row_data(row).get("coauthors", []) as Array).is_empty():
			list.select_only(row)
			break
	await _shot(out, "%02d-coauthors-selected" % step)
	step += 1
	# The commit with the most refs, for the details' chips.
	var most: int = 0
	for row: int in list.row_count():
		if (list.row_data(row).get("refs", []) as Array).size() > (list.row_data(most).get("refs", []) as Array).size():
			most = row
	list.select_only(most)
	var wanted: String = list.hash_at(most)
	if not await _wait(func() -> bool: return history.details().commit_oid() == wanted):
		return
	await _shot(out, "%02d-details-refs" % step)
	step += 1
	var header: CommitHeader = history.details().header()
	for chip: RefChip in header.ref_chips():
		if not chip.labels.is_empty():
			var press: InputEventMouseButton = InputEventMouseButton.new()
			press.button_index = MOUSE_BUTTON_LEFT
			press.pressed = true
			chip.gui_input.emit(press)
			_print_rows(header.refs_popover())
			await _shot(out, "%02d-details-refs-popover" % step, [header.refs_popover()],
					[chip.get_global_transform() * Vector2(0.0, chip.size.y)])
			step += 1
			header.refs_popover().hide()
			break
	# The first two rows with a counted chip, each with its popover open; the
	# first also with a ref's menu over it. (The list may be reloading after a
	# fetch: wait for its rows and their chips.)
	if not await _wait(func() -> bool: return list.row_count() > 3 and not list.chip_rects(0).is_empty()):
		return
	var counted: Array = []
	for row: int in list.row_count():
		for hit: Array in list.chip_rects(row):
			if (hit[1] as Dictionary).has("labels") and counted.size() < 2:
				counted.append([row, hit])
				break
	var popover: RefsPopover = history.refs_popover()
	for index: int in counted.size():
		var row: int = counted[index][0]
		var hit: Array = counted[index][1]
		var at: Vector2 = _open_popover(list, row, hit)
		_print_rows(popover)
		await _shot(out, "%02d-refs-popover-row-%d" % [step, row], [popover], [at])
		step += 1
		if index == 0 and popover.visible:
			popover.choose(0)
			await _shot(out, "%02d-refs-popover-menu" % step, [popover, page.context_menu()],
					[at, at + _row_corner(popover, 0)])
			step += 1
			page.close_menu()
			# The keys on the second row, the mouse over the third (drawn in: an
			# off-screen window's popup gets no hover from pushed moves).
			if popover.names().size() > 2:
				popover.row_button(1).grab_focus()
				var hovered: Button = popover.row_button(2)
				hovered.add_theme_stylebox_override(&"normal", hovered.get_theme_stylebox(&"hover"))
				_print_rows(popover)
				await _shot(out, "%02d-refs-popover-keys-and-hover" % step, [popover], [at])
				hovered.remove_theme_stylebox_override(&"normal")
				step += 1
			popover.hide()
			Actions.run_action(&"view.theme_light")
			at = _open_popover(list, row, hit)
			# After the popover's own focus (deferred, without the bar).
			await get_tree().process_frame
			popover.row_button(0).grab_focus()
			await _shot(out, "%02d-refs-popover-light" % step, [popover], [at])
			step += 1
			Actions.run_action(&"view.theme_dark")
		popover.hide()
	if not search.is_empty():
		history.search_field().set_text(search)
		if not await _wait(func() -> bool: return history.status_text().contains("/")):
			return
		var marked: Array = []
		for row: int in list.row_count():
			for hit: Array in list.chip_rects(row):
				var item: Dictionary = hit[1]
				if item.has("labels") and str(item["labels"]).containsn(search):
					marked = [row, hit]
					break
			if not marked.is_empty():
				break
		await _shot(out, "%02d-search-counted-chip" % step)
		step += 1
		if not marked.is_empty():
			var at: Vector2 = _open_popover(list, marked[0], marked[1])
			_print_rows(popover)
			await _shot(out, "%02d-search-refs-popover" % step, [popover], [at])
			step += 1
			popover.hide()
		else:
			printerr("history_rows_screenshots: no counted chip holds a ref matching ", search)
		history.search_field().set_text("")
	Actions.run_action(&"history.toggle_compact")
	await _shot(out, "%02d-compact" % step)
	step += 1
	Actions.run_action(&"view.theme_light")
	await _shot(out, "%02d-compact-light" % step)
	step += 1
	Actions.run_action(&"view.theme_dark")
	Actions.run_action(&"history.toggle_compact")
	get_window().size = get_window().min_size
	await _shot(out, "%02d-two-line-narrow" % step)
	step += 1
	if not counted.is_empty():
		await get_tree().process_frame
		var narrow: Array = []
		for hit: Array in list.chip_rects(counted[0][0]):
			if (hit[1] as Dictionary).has("labels"):
				narrow = hit
		if not narrow.is_empty():
			var at: Vector2 = _open_popover(list, counted[0][0], narrow)
			await _shot(out, "%02d-refs-popover-narrow" % step, [popover], [at])
			popover.hide()
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("history_rows_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## Opens the popover of `row`'s counted chip `hit` (`[rect, item]`) as a
## click would; returns where it opens in the window (the OS keeps an
## off-screen window's popups on screen, so the shot draws them there).
func _open_popover(list: CommitList, row: int, hit: Array) -> Vector2:
	var chip: Rect2 = hit[0]
	var under: Vector2 = Vector2(chip.position.x, chip.end.y)
	list.refs_requested.emit(row, under, (hit[1] as Dictionary)["labels"])
	return list.get_global_transform() * under


## Where row `index`'s menu opens, from the popover's corner.
func _row_corner(popover: RefsPopover, index: int) -> Vector2:
	var button: Button = popover.row_button(index)
	return button.get_global_transform() * Vector2(button.size.x, 0.0)


func _print_rows(popover: RefsPopover) -> void:
	for index: int in popover.names().size():
		var line: RefsPopover.Line = popover.line(index)
		var button: Button = popover.row_button(index)
		print("ROW %d prefix '%s' name '%s' also '%s' marked '%s'%s%s" % [index, line.prefix_string,
				line.name_string, line.also_string, line.marked,
				" KEYS" if button.has_focus(false) else "", " HOVER" if button.is_hovered() else ""])


## Saves the window, with `popups` (native windows) drawn over it in order,
## each at its `anchors` entry (window coordinates) when given, else where
## it is on screen.
func _shot(out: String, file_name: String, popups: Array[Window] = [], anchors: Array[Vector2] = []) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var path: String = out.path_join(file_name + ".png")
	var image: Image = get_viewport().get_texture().get_image()
	for popup: Window in popups:
		if not popup.visible:
			continue
		var over: Image = popup.get_texture().get_image()
		over.convert(image.get_format())
		var index: int = popups.find(popup)
		var at: Vector2i = Vector2i(anchors[index]) if index < anchors.size() \
				else popup.position - get_window().position
		at = at.clamp(Vector2i.ZERO, Vector2i(maxi(0, image.get_width() - over.get_width()),
				maxi(0, image.get_height() - over.get_height())))
		image.blend_rect(over, Rect2i(Vector2i.ZERO, over.get_size()), at)
	image.save_png(path)
	print("SHOT ", path)
