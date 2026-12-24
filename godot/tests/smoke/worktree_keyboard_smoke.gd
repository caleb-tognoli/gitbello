extends SmokeTest

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	if fixtures_dir().is_empty():
		return
	var embedded: bool = get_tree().root.gui_embed_subwindows
	get_tree().root.gui_embed_subwindows = DisplayServer.get_name() == "headless"
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(fixtures_dir().path_join("repo-10"))
	expect(await wait_until(func() -> bool: return page.session.worktrees().size() == 2 and page.session.is_ready()),
			"two worktrees are ready")
	var strip: WorktreeStrip = page.strip()
	expect(await wait_until(func() -> bool: return strip.visible), "the strip shows")
	expect(strip.set_pinned(String(page.session.worktrees()[1]["path"]), true), "the linked one is pinned")
	expect_eq(strip.order_key, page.key(), "the strip keeps its order under the repository's key")
	var first: WorktreeChip = strip.chips()[0]
	var second: WorktreeChip = strip.chips()[1]
	first.grab_focus()
	expect(first.has_focus(), "selected chip accepts focus")
	press("Tab")
	expect(second.has_focus(), "Tab reaches the next chip")
	expect(first.selected and not second.selected, "focus does not select a worktree")
	press("Shift+Tab")
	expect(first.has_focus(), "Shift+Tab returns to the first chip")
	press("Tab")
	press("Shift+F10")
	expect(await wait_until(func() -> bool: return page.context_menu().visible), "Shift+F10 opens the chip menu")
	expect("Lock…" in page.menu_labels() and "Delete…" in page.menu_labels(), "menu targets the focused linked chip, not the selected main worktree")
	await _popup_key("Escape", page.context_menu())
	await get_tree().process_frame
	expect(not page.context_menu().visible, "Escape closes the context menu")
	expect(second.has_focus(), "Escape restores chip focus")
	press("Menu")
	expect(await wait_until(func() -> bool: return page.context_menu().visible), "Menu key opens the chip menu")
	var context: PopupMenu = page.context_menu()
	for i: int in context.item_count:
		await _popup_key("Down", context)
		if context.get_item_text(context.get_focused_item()) == "Lock…":
			break
	await _popup_key("Enter", context)
	expect(page.ops().form().visible, "arrows and Enter run the focused chip's Lock action")
	expect(first.selected, "opening a nonselected chip's action does not switch worktrees")
	page.ops().form().hide()
	var chosen: Array[String] = []
	strip.worktree_chosen.connect(func(path: String) -> void: chosen.append(path))
	second.grab_focus()
	press("Enter")
	expect(await wait_until(func() -> bool: return second.selected), "Enter activates the focused worktree")
	expect_eq(chosen.size(), 1, "Enter activates only once")
	expect(not second.has_focus(), "activation focuses the worktree view")
	first.grab_focus()
	press("Space")
	expect(first.selected, "Space activates the first chip")
	expect_eq(chosen.size(), 2, "Space activates only once")
	press("Ctrl+2")
	expect(second.selected, "Ctrl+2 still selects the second worktree")
	press("Ctrl+1")
	expect(first.selected, "Ctrl+1 still selects the first worktree")
	press("Ctrl+QuoteLeft")
	expect(await wait_until(func() -> bool: return second.selected), "Ctrl+` shows the previous worktree")
	press("Ctrl+QuoteLeft")
	expect(await wait_until(func() -> bool: return first.selected), "Ctrl+` again flips back")
	press("Ctrl+Shift+W")
	await get_tree().process_frame
	expect(strip.all_list().visible and strip.all_list().filter_field().text_box().has_focus(),
			"Ctrl+Shift+W opens the worktree list with the filter focused")
	await _popup_key("Escape", strip.all_list())
	# The worktree actions are in the list's footer.
	strip.list_button().grab_focus()
	press("Enter")
	var all_list: WorktreeListPopover = strip.all_list()
	await get_tree().process_frame
	expect(all_list.visible and all_list.filter_field().text_box().has_focus(),
			"Enter on the worktree icon opens the list with the filter focused")
	all_list.footer_button(&"task.new").pressed.emit()
	expect(await wait_until(func() -> bool: return page.ops().form().visible), "the list's New worktree opens its form")
	expect(not all_list.visible, "and closes the list")
	page.ops().form().hide()
	await _overflow(strip)
	await _reorder(strip)
	main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame
	get_tree().root.gui_embed_subwindows = embedded


func _overflow(source: WorktreeStrip) -> void:
	var template: Dictionary = source.chips()[0].worktree.duplicate()
	var strip: WorktreeStrip = WorktreeStrip.new()
	add_child(strip)
	strip.size = Vector2(600.0, 60.0)
	strip.order_key = "/keyboard/worktree-00"
	var worktrees: Array[Dictionary] = []
	for i: int in 14:
		var wt: Dictionary = template.duplicate()
		wt["path"] = "/keyboard/worktree-%02d" % i
		wt["name"] = "worktree-%02d-long-name" % i
		wt["is_main"] = i == 0
		worktrees.append(wt)
	strip.show_worktrees(worktrees, String(worktrees[0]["path"]))
	for wt: Dictionary in worktrees:
		strip.set_pinned(String(wt["path"]), true)
	await get_tree().process_frame
	await get_tree().process_frame
	strip.chips()[0].grab_focus()
	for i: int in 13:
		press("Tab")
		await get_tree().process_frame
	expect(strip.chips()[13].has_focus(), "Tab reaches worktrees beyond the nine numbered shortcuts")
	strip.chips()[0].grab_focus()
	press("Shift+Tab")
	var all: Button = get_viewport().gui_get_focus_owner() as Button
	expect(all == strip.list_button() and all.tooltip_text == "Worktrees", "the worktree list's button is in the Tab order before the chips")
	press("Enter")
	var list: WorktreeListPopover = strip.all_list()
	await get_tree().process_frame
	expect(list.visible and list.rows().size() == 14, "Enter opens all worktrees")
	if list.visible:
		expect(list.filter_field().text_box().has_focus(), "the filter has the focus")
		expect_eq(list.target_index(), 0, "Enter in the filter would choose the shown worktree")
		await _popup_key("Down", list)
		expect_eq(list.focused_index(), 0, "Down moves to the shown worktree's row")
		await _popup_key("Down", list)
		expect_eq(list.focused_index(), 1, "Down moves to the next worktree")
		await _popup_key("Up", list)
		await _popup_key("Up", list)
		expect(list.filter_field().text_box().has_focus(), "Up on the first row goes back to the filter")
		await _popup_key("Down", list)
		await _popup_key("Escape", list)
		expect(not list.visible, "Escape closes the worktree list")
		expect(all.has_focus(), "Escape returns focus to the worktree icon")
		var chosen: Array[String] = []
		strip.worktree_chosen.connect(func(path: String) -> void: chosen.append(path))
		press("Enter")
		await get_tree().process_frame
		list.set_filter("ree-07")
		expect_eq(list.rows().size(), 1, "the filter keeps the matching worktree")
		expect_eq(list.target_index(), 0, "and Enter would choose it")
		await _popup_key("Enter", list)
		expect_eq(chosen, [String(worktrees[7]["path"])] as Array[String], "Enter in the filter chooses the match")
	strip.chips()[13].grab_focus()
	var focused_path: String = strip.chips()[13].path()
	worktrees[13]["name"] = "aaa-reordered"
	strip.show_worktrees(worktrees, String(worktrees[0]["path"]))
	var restored: WorktreeChip = get_viewport().gui_get_focus_owner() as WorktreeChip
	expect(restored != null and restored.path() == focused_path, "refresh preserves focused worktree by path")
	worktrees.remove_at(13)
	strip.show_worktrees(worktrees, String(worktrees[0]["path"]))
	expect(strip.chips()[0].has_focus(), "removing the focused worktree falls back to the selected chip")
	all.grab_focus()
	strip.size.x = 10000.0
	await get_tree().process_frame
	await get_tree().process_frame
	expect(strip.flow().line_count() == 1 and all.visible and all.has_focus(), "resizing to one line keeps the worktree icon and its focus")
	strip.queue_free()
	await get_tree().process_frame


## Alt+Left/Right moves a focused linked chip, the order is kept under the
## repository's key and a new worktree has no chip until it is shown;
## Alt+Left on its temporary chip pins it.
func _reorder(source: WorktreeStrip) -> void:
	var template: Dictionary = source.chips()[0].worktree.duplicate()
	var worktrees: Array[Dictionary] = []
	for folder: String in ["main", "a", "b", "c"]:
		var wt: Dictionary = template.duplicate()
		wt["path"] = "/reorder/" + folder
		wt["name"] = folder
		wt["is_main"] = folder == "main"
		worktrees.append(wt)
	var strip: WorktreeStrip = WorktreeStrip.new()
	strip.order_key = "/reorder/main"
	add_child(strip)
	strip.show_worktrees(worktrees, "/reorder/main")
	for folder: String in ["a", "b", "c"]:
		strip.set_pinned("/reorder/" + folder, true)
	expect_eq(_names(strip), ["main", "a", "b", "c"], "chips are in the order they were pinned")
	strip.chips()[1].grab_focus()
	press("Alt+Right")
	expect_eq(_names(strip), ["main", "b", "a", "c"], "Alt+Right moves the focused chip on")
	var focused: WorktreeChip = get_viewport().gui_get_focus_owner() as WorktreeChip
	expect(focused != null and focused.path() == "/reorder/a", "the moved chip keeps the focus")
	press("Alt+Left")
	press("Alt+Left")
	expect_eq(_names(strip), ["main", "a", "b", "c"], "Alt+Left stops after the main worktree")
	strip.chips()[0].grab_focus()
	press("Alt+Right")
	expect_eq(_names(strip), ["main", "a", "b", "c"], "the main worktree's chip doesn't move")
	expect(strip.move_chip("/reorder/c", 0), "a chip moves to a place")
	var added: Dictionary = template.duplicate()
	added["path"] = "/reorder/0-new"
	added["name"] = "0-new"
	added["is_main"] = false
	worktrees.append(added)
	strip.show_worktrees(worktrees, "/reorder/main")
	expect_eq(_names(strip), ["main", "c", "a", "b"], "the order is kept and a new worktree isn't pinned")
	strip.show_worktrees(worktrees, "/reorder/0-new")
	expect_eq(_names(strip), ["main", "c", "a", "b", "0-new"], "its chip goes last once it shows")
	strip.chips()[4].grab_focus()
	press("Alt+Left")
	expect(strip.is_pinned("/reorder/0-new"), "Alt+Left on the temporary chip pins it")
	expect_eq(_names(strip), ["main", "c", "a", "b", "0-new"], "in its place")
	strip.queue_free()
	await get_tree().process_frame


static func _names(strip: WorktreeStrip) -> Array[String]:
	var out: Array[String] = []
	for chip: WorktreeChip in strip.chips():
		out.append(String(chip.worktree["name"]))
	return out


func _popup_key(shortcut: String, popup: Window) -> void:
	var event: InputEventKey = Shortcuts.parse(shortcut)
	event.window_id = popup.get_window_id()
	Input.parse_input_event(event)
	await get_tree().process_frame
	event = event.duplicate() as InputEventKey
	event.pressed = false
	Input.parse_input_event(event)
	await get_tree().process_frame
