extends Node
## Changes' All files mode in numbered shots, dark then light: the filter's
## options popover with Diff (drawn in), the cards with a partly ticked file
## (2x crops of its header's box and of its gutter), a group row's box (2x
## crop), a rename's and an image's cards with their file's box only,
## beside ticked ones, a card header's menu and a card's diff menu (drawn
## in), Find across two cards and F3 into the other, Ctrl+H's replace row
## (2x crop of the bar), a Replace in a card (its draft's dot and the next
## match), Replace all's toast (then undone), a refresh adding a
## card above and below the top one and dropping one (before, after), a
## commit of the top card's file and the one above it, the view moving
## onto the next card (before, after), View → Changes (drawn in), the
## Save / Discard / Cancel question before turning on (drawn in), typing
## in a card (the dot on its header and row, 2x crops), the question a
## click in another card asks (drawn in), Find counting the unsaved text,
## the caret crossed into the card above after Save, side by side, a file
## reverted outside kept as a card with the changed-on-disk strip (2x crop)
## and its file-only menu (drawn in), conflicts in cards (the resolver
## cards with a 2x crop of a bar, Find across files counting their rows and
## F3 into the next resolver card, Open resolver, F8 into the next card and
## onto a card without blocks, a binary image's card, a choice's strip,
## the last choice moving on, Undo bringing the card back, Show changes,
## Show base with a base beside a card without one (git's default markers,
## 2x crop), a block's menu drawn in, a 3x crop of the strip's conflict
## marks, Both ▾ drawn in, typing in a resolver card (2x crop of its dot)
## and the question F8 into another card then asks (drawn in)), then the
## minimum window width: the changes, then the conflict cards (a.txt's bar
## with a 2x crop, the modify/delete card's buttons). Each shot prints the top card, the
## selected file, the cards on screen with their check boxes (and a
## resolver's bar, side bar and cursor block) and the generation. Builds two repositories in `<work>` (throwaway); it saves
## All files mode and the text mode, so launch with `GITBELLO_CONFIG` set
## to a scratch file.
##
##   --work=<empty dir> --out=<dir>

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 0
var _anchor: Vector2 = Vector2.ZERO
var _main: Main = null
var _view: ChangesView = null
var _stream: DiffStream = null
var _session: RepoSession = null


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
		printerr("changes_stream_screenshots: pass --work=<empty dir> --out=<dir> with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	Core.set_changes_all_files(false)
	Core.set_diff_mode("text", "unified")
	get_window().size = Vector2i(1500, 900)
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	for theme: String in ["dark", "light"]:
		var repo: String = work.path_join("changes-" + theme)
		var conflicted: String = work.path_join("conflict-" + theme)
		_build_repo(repo)
		_build_conflict(conflicted)
		Actions.run_action(StringName("view.theme_" + theme))
		if not await _walk(repo, conflicted, "" if theme == "dark" else "light-"):
			return
	Core.set_changes_all_files(false)
	print("changes_stream_screenshots: %d shots" % _step)
	get_tree().quit(0)


func _walk(repo: String, conflicted: String, prefix: String) -> bool:
	get_window().size = Vector2i(1500, 900)
	var page: RepoTab = _main.open_repo(repo)
	_session = page.session
	if not await _wait(func() -> bool: return _session.is_ready() and _session.change_count() >= 9):
		return false
	var groups: Array[Dictionary] = [{"name": "Lockfiles", "patterns": PackedStringArray(["*.lock"]), "on": true}]
	_session.set_global_folded(groups)
	page.show_view(WorktreeView.View.CHANGES)
	_view = page.changes()
	_stream = _view.changes_stream()
	var list: ChangeList = _view.list()
	if not await _wait(func() -> bool: return list.row_count() > 0):
		return false
	list.select_only(_session.change_index("src/app.gd"))

	# The filter's options popover with Diff: All files.
	var field: FilterField = _view.filter_field()
	field.open_options()
	var popover: OptionsPopover = field.options_popover()
	(popover.control("diff") as SegmentedControl).selected.emit("all")
	_anchor = field.global_position + Vector2(field.size.x - 260.0, field.size.y)
	await _popup_shot(popover, prefix + "options-diff-all-files")
	popover.hide()
	if not await _wait(func() -> bool: return _stream.entry_count() >= 8 and _top_ready()):
		return false

	# Ticks: app.gd partly, config.gd whole, the lockfiles group.
	_session.pick_all(false)
	list.pick_toggled.emit(PackedStringArray(["src/config.gd", "src/app.gd", "docs/guide.md"]), true)
	list.pick_toggled.emit(list.group_paths("Lockfiles"), true)
	var app: DiffPanel = await _card("src/app.gd")
	if app == null:
		return false
	if not await _wait(func() -> bool: return app.card_check().state == "all"):
		return false
	var row: int = _changed_row(app.view())
	app.view().pick_clicked.emit(PackedInt32Array([int(app.view().line(row)["index"])]), false)
	if not await _wait(func() -> bool: return app.card_check().state == "partial"):
		return false
	_stream.scroll_to_entry(0)
	await _shot(prefix + "cards-ticked")
	var image: Image = get_viewport().get_texture().get_image()
	var header: Rect2 = app.header_panel().get_global_rect()
	_crop(image, Rect2(header.position.x, header.position.y, 360.0, header.size.y + 4.0), 2, "%02d-%scard-box-2x.png" % [_step, prefix])
	var lines: Rect2 = app.view().get_global_rect()
	_crop(image, Rect2(lines.position.x, lines.position.y + row * app.view().row_height() - 60.0, 360.0, 140.0), 2,
			"%02d-%scard-gutter-2x.png" % [_step, prefix])
	var group: int = _stream.group_entry("Lockfiles")
	_stream.scroll_to_entry(maxi(0, group - 1))
	await _shot(prefix + "group-row-box")
	image = get_viewport().get_texture().get_image()
	var stream_box: Rect2 = _stream.get_global_rect()
	_crop(image, Rect2(stream_box.position.x, stream_box.position.y + _stream.entry_y(group) - 6.0, 360.0, 36.0), 2,
			"%02d-%sgroup-row-box-2x.png" % [_step, prefix])

	# A rename and an image beside ticked cards: the file's box, no line boxes.
	var rename_card: DiffPanel = await _card("docs/guide.md")
	if rename_card == null:
		return false
	_stream.scroll_to_entry(_entry("assets/icon.png") - 1)
	await _wait(func() -> bool: return _ready_entry(_entry("assets/icon.png")))
	await _shot(prefix + "file-box-on-rename-and-image")

	# The card menus.
	var config: DiffPanel = await _card("src/config.gd")
	if config == null:
		return false
	_anchor = config.header_panel().global_position + Vector2(160.0, config.header_height())
	config.header_menu_requested.emit(config.header_panel().get_screen_position() + Vector2(160.0, config.header_height()))
	await _popup_shot(_view.context_menu(), prefix + "card-header-menu")
	_view.context_menu().hide()
	var line: int = _changed_row(config.view())
	config.view().select_only(line)
	var at: Vector2 = Vector2(220.0, (line + 1) * config.view().row_height())
	_anchor = config.view().global_position + at
	_stream.diff_menu_requested.emit(config, config.view().get_screen_position() + at)
	await _popup_shot(_view.context_menu(), prefix + "card-diff-menu")
	_view.context_menu().hide()

	# Find across two cards, F3 into the other.
	_stream.scroll_to_entry(0)
	await _wait(func() -> bool: return _top_ready())
	await _settle()
	_stream.shown_panels()[0].view().grab_focus()
	Actions.run_action(&"diff.find")
	var bar: StreamFind = _stream.find_bar()
	bar.field().set_text("tuned")
	if not await _wait(func() -> bool: return bar.count_text() == "1/2"):
		return false
	await _shot(prefix + "find-across-cards")
	Actions.run_action(&"diff.find_next")
	await _wait(func() -> bool: return bar.count_text() == "2/2" and not _stream.has_pending())
	await _shot(prefix + "find-f3-into-the-other-card")
	# Ctrl+H: the replace row; Replace in a card, then Replace all.
	Actions.run_action(&"diff.replace")
	bar.replace_field().set_text("tweaked")
	await _shot(prefix + "replace-row")
	var bar_box: Rect2 = bar.get_global_rect().grow(6.0)
	_crop(get_viewport().get_texture().get_image(), bar_box, 2, "%02d-%sreplace-row-2x.png" % [_step, prefix])
	bar.replace_one()
	if not await _wait(func() -> bool:
			return bool(_session.draft_status().get("dirty", false)) and bar.count_text().ends_with("/1") \
					and not _stream.has_pending()):
		return false
	await _settle()
	await _shot(prefix + "replace-one-in-a-card")
	_session.discard_draft()
	if not await _wait(func() -> bool: return bar.count_text().ends_with("/2") and not _stream.has_pending()):
		return false
	bar.replace_all()
	var app_path: String = repo.path_join("src/app.gd")
	if not await _wait(func() -> bool: return FileAccess.get_file_as_string(app_path).contains("tweaked")):
		return false
	await _settle()
	await _shot(prefix + "replace-all-toast")
	_session.undo_search_replace()
	if not await _wait(func() -> bool: return FileAccess.get_file_as_string(app_path).contains("tuned")):
		return false
	bar.close()

	# A refresh adds a card above and below the top one, then drops one.
	await _top_at("src/config.gd", 40.0)
	await _shot(prefix + "refresh-before")
	_write(repo, "src/aaa_new.gd", "extends Node\n")
	_write(repo, "src/zzz_new.gd", "extends Node\n")
	_git(repo, ["checkout", "--", "notes.txt"])
	_session.refresh()
	if not await _wait(func() -> bool: return _has("src/zzz_new.gd") and _has("src/aaa_new.gd") and not _has("notes.txt")):
		return false
	await _shot(prefix + "refresh-after-two-added-one-gone")

	# A commit of the first two of three files, the view on the second.
	await _top_at("src/config.gd", 0.0)
	await _shot(prefix + "commit-two-before")
	_git(repo, ["-c", "user.name=Shots", "-c", "user.email=shots@example.com", "commit", "-q", "-m", "two", "--",
			"src/app.gd", "src/config.gd"])
	_session.refresh()
	if not await _wait(func() -> bool: return not _has("src/config.gd") and not _has("src/app.gd")):
		return false
	await _shot(prefix + "commit-two-after")

	# View → Changes ▸, drawn beside the View menu.
	var bar_menu: AppMenuBar = _main.menu_bar()
	var view_index: int = 0
	for i: int in bar_menu.get_menu_count():
		if String(AppMenuBar.MENUS[i][0]) == "View":
			view_index = i
	var view_menu: ActionMenu = bar_menu.menu("View")
	bar_menu.labels("View")
	_anchor = Vector2(8 + 60 * view_index, bar_menu.size.y)
	view_menu.popup(Rect2i(Vector2i(bar_menu.get_screen_position()) + Vector2i(_anchor), Vector2i.ZERO))
	await _popup_shot(view_menu, prefix + "view-menu-changes", "Changes")
	view_menu.hide()

	# Turning on with unsaved typing asks first.
	Actions.run_action(&"changes.all_files")
	list.select_only(_session.change_index("src/player.gd"))
	if not await _wait(func() -> bool: return bool(_session.draft_status().get("ready", false))):
		return false
	_session.draft_replace(Vector2i(0, 0), Vector2i(0, 0), "# edited\n", "type")
	if not await _wait(func() -> bool: return _view.unsaved().is_dirty()):
		return false
	Actions.run_action(&"changes.all_files")
	var dialog: FormDialog = _view.unsaved().open_dialog()
	if dialog != null:
		_anchor = Vector2(450.0, 300.0)
		await _popup_shot(dialog, prefix + "unsaved-question")
		_view.unsaved().answer("discard")
	if not await _wait(func() -> bool: return _view.changes_all_files() and _top_ready()):
		return false

	if not await _typing(repo, prefix):
		return false

	if not await _conflicts(conflicted, prefix):
		return false

	# The minimum window width.
	var back: RepoTab = _main.open_repo(repo)
	_session = back.session
	_view = back.changes()
	_stream = _view.changes_stream()
	get_window().size = Vector2i(get_window().min_size.x, 860)
	_stream.scroll_to_entry(0)
	await _shot(prefix + "minimum-width")
	if not await _conflicts_narrow(conflicted, prefix):
		return false
	get_window().size = Vector2i(1500, 900)
	Actions.run_action(&"changes.all_files")
	_session.set_global_folded([] as Array[Dictionary])
	return true


## Conflicts in cards: the resolver cards, Open resolver, F8 across the
## cards (a binary image's card one stop), a choice's strip, the last
## choice moving on, Undo, Show changes, Show base, a block's menu, the
## strip's marks, Both ▾, and typing in a resolver card with F8's question.
func _conflicts(conflicted: String, prefix: String) -> bool:
	var page: RepoTab = _main.open_repo(conflicted)
	_session = page.session
	if not await _wait(func() -> bool: return _session.is_ready() and _session.change_count() == 5):
		return false
	page.show_view(WorktreeView.View.CHANGES)
	_view = page.changes()
	_stream = _view.changes_stream()
	if not await _wait(func() -> bool: return _stream.entry_count() == 5):
		return false
	var a: DiffPanel = await _card("a.txt")
	if a == null or not await _wait(func() -> bool: return a.conflict_bar_text().begins_with("main · feat")):
		return false
	_stream.scroll_to_entry(0)
	await _shot(prefix + "conflict-cards")
	var image: Image = get_viewport().get_texture().get_image()
	a = _stream.panel_of_file(_stream.file_of_path("a.txt"))
	_crop(image, Rect2(a.global_position, Vector2(a.size.x, _stream.header_height() + 4.0 * _stream.row_height())), 2,
			"%02d-%sconflict-card-bar-2x.png" % [_step, prefix])

	# Find across files counts the resolver cards' rows: theirs in a.txt's
	# two blocks and in b.txt's.
	a.view().grab_focus()
	Actions.run_action(&"diff.find")
	var bar: StreamFind = _stream.find_bar()
	bar.field().set_text("feat")
	if not await _wait(func() -> bool: return bar.count_text() == "1/3"):
		return false
	await _shot(prefix + "find-in-resolver-cards")
	print("FIND %s in %s" % [bar.count_text(), _stream.entry(_stream.entry_of_file(bar.current_file())).get("path", "-")])
	Actions.run_action(&"diff.find_next")
	Actions.run_action(&"diff.find_next")
	if not await _wait(func() -> bool:
		return bar.count_text() == "3/3" and bar.current_file() == _stream.file_of_path("b.txt") and not _stream.has_pending()):
		return false
	await _shot(prefix + "find-f3-into-the-next-resolver-card")
	print("FIND %s in %s" % [bar.count_text(), _stream.entry(_stream.entry_of_file(bar.current_file())).get("path", "-")])
	bar.close()
	_stream.scroll_to_entry(0)

	Actions.run_action(&"operation.open_resolver")
	await _wait(func() -> bool: return _cursor_block("a.txt") == 0)
	await _shot(prefix + "open-resolver-first-block")
	Actions.run_action(&"conflict.next")
	Actions.run_action(&"conflict.next")
	await _wait(func() -> bool: return _cursor_block("b.txt") == 0)
	await _shot(prefix + "f8-into-the-next-card")
	Actions.run_action(&"conflict.next")
	await _wait(func() -> bool: return _stream.selected_file == _stream.file_of_path("gone.txt"))
	await _shot(prefix + "f8-onto-a-card-without-blocks")
	Actions.run_action(&"conflict.next")
	await _wait(func() -> bool: return _stream.selected_file == _stream.file_of_path("logo.png") \
			and _ready_entry(_entry("logo.png")))
	await _shot(prefix + "binary-image-conflict-card")

	Actions.run_action(&"conflict.next")
	await _wait(func() -> bool: return _cursor_block("a.txt") == 0)
	var chose: int = Time.get_ticks_usec()
	Actions.run_action(&"conflict.use_ours")
	if not await _wait(func() -> bool:
		var card: DiffPanel = _stream.panel_of_file(_stream.file_of_path("a.txt"))
		return card != null and card.view().choice_undo_shown()):
		return false
	print("TIME choice to the card redrawn: %.1f ms (to the frame after)" % ((Time.get_ticks_usec() - chose) / 1000.0))
	await _shot(prefix + "choice-strip")

	var b: DiffPanel = await _card("b.txt")
	b.view().grab_focus()
	b.view().select_only(b.view().find_block_header(-1, true, 0))
	Actions.run_action(&"conflict.use_theirs")
	# The move on lands before the status that clears b.txt's conflict;
	# then the selection follows the top card again.
	if not await _wait(func() -> bool: return _stream.selected_file == _stream.file_of_path("gone.txt")):
		return false
	if not await _wait(func() -> bool: return not _stream.entry_conflicted(_entry("b.txt"))):
		return false
	await _shot(prefix + "last-choice-moves-on")
	Actions.run_action(&"conflict.undo")
	if not await _wait(func() -> bool: return _cursor_block("b.txt") == 0):
		return false
	await _shot(prefix + "undo-brings-the-card-back")

	var gone: DiffPanel = await _card("gone.txt")
	gone.card_action.emit("show_changes")
	if not await _wait(func() -> bool:
		var card: DiffPanel = _stream.panel_of_file(_stream.file_of_path("gone.txt"))
		return card != null and not card.side_bar_text().is_empty() and _ready_entry(_entry("gone.txt"))):
		return false
	await _shot(prefix + "show-changes-in-a-card")

	a = await _card("a.txt")
	var rows: int = a.view().row_count()
	a.base_button().toggled.emit(true)
	if not await _wait(func() -> bool:
		var card: DiffPanel = _stream.panel_of_file(_stream.file_of_path("a.txt"))
		return card != null and card.view().row_count() > rows):
		return false
	_stream.scroll_to_entry(0)
	await _shot(prefix + "show-base-with-and-without-a-base")
	b = _stream.panel_of_file(_stream.file_of_path("b.txt"))
	if b != null:
		_crop(get_viewport().get_texture().get_image(), Rect2(b.global_position, Vector2(b.size.x, _stream.header_height())), 2,
				"%02d-%sdefault-markers-base-greyed-2x.png" % [_step, prefix])
	a = _stream.panel_of_file(_stream.file_of_path("a.txt"))
	a.base_button().toggled.emit(false)
	await _wait(func() -> bool:
		var card: DiffPanel = _stream.panel_of_file(_stream.file_of_path("a.txt"))
		return card != null and card.view().row_count() == rows)

	# A block's menu, from a right-click in a.txt's card.
	a = await _card("a.txt")
	var header: int = a.view().find_block_header(-1, true, 0)
	a.view().grab_focus()
	a.view().select_only(header)
	_anchor = a.view().global_position + Vector2(160.0, 40.0)
	a.view().context_menu_requested.emit(header, Vector2(160.0, 40.0))
	await _popup_shot(_view.context_menu(), prefix + "block-menu")
	_view.context_menu().hide()

	# The strip's conflict marks.
	await _shot(prefix + "strip-conflict-marks")
	var strip: Control = _stream.strip()
	_crop(get_viewport().get_texture().get_image(), Rect2(strip.global_position, strip.size), 3,
			"%02d-%sstrip-conflict-marks-3x.png" % [_step, prefix])

	# Both ▾ on a.txt's block, drawn in under its button.
	a = await _card("a.txt")
	header = a.view().find_block_header(-1, true, 0)
	var button: Rect2 = a.view().block_button_rect(header, "both")
	a.view().block_action.emit(0, "both")
	var both: ActionMenu = _open_menu()
	if both != null:
		_anchor = a.view().global_position + button.position + Vector2(0.0, button.size.y)
		await _popup_shot(both, prefix + "both-menu")
		both.hide()

	# Typing in a resolver card (its first line, outside the block), then
	# the question F8 into another card asks.
	a = await _card("a.txt")
	var first: int = -1
	for r: int in a.view().row_count():
		if a.view().editable_line(r) == 0:
			first = r
			break
	_click(a, first)
	if not await _wait(func() -> bool: return _stream.typing_in(a) and bool(_session.draft_status().get("ready", false))):
		return false
	_key(KEY_END)
	_type(" typed")
	if not await _wait(func() -> bool: return _view.unsaved().is_dirty() and a.is_unsaved_shown()):
		return false
	await _shot(prefix + "typing-in-a-resolver-card")
	var top: Rect2 = a.header_panel().get_global_rect()
	_crop(get_viewport().get_texture().get_image(), Rect2(top.position.x, top.position.y, 520.0, top.size.y + 4.0), 2,
			"%02d-%sresolver-card-dot-2x.png" % [_step, prefix])
	a.view().select_only(a.view().find_block_header(-1, true, 0))
	Actions.run_action(&"conflict.next")
	if not await _wait(func() -> bool: return _view.unsaved().open_dialog() != null):
		return false
	_anchor = Vector2(450.0, 300.0)
	await _popup_shot(_view.unsaved().open_dialog(), prefix + "f8-asks-with-unsaved-typing")
	_view.unsaved().answer("discard")
	return await _wait(func() -> bool: return not _view.unsaved().is_dirty())


## The conflict cards at the minimum window width: a.txt's bar and a block
## header (2x crop), and the modify/delete card's three buttons.
func _conflicts_narrow(conflicted: String, prefix: String) -> bool:
	var page: RepoTab = _main.open_repo(conflicted)
	_session = page.session
	_view = page.changes()
	_stream = _view.changes_stream()
	var a: DiffPanel = await _card("a.txt")
	if a == null or not await _wait(func() -> bool: return not a.conflict_bar_text().is_empty()):
		return false
	await _top_at("a.txt", 0.0)
	a = _stream.panel_of_file(_stream.file_of_path("a.txt"))
	print("  a.txt: card %.0f wide, header needs %.0f" % [a.size.x, a.header_panel().get_combined_minimum_size().x])
	await _shot(prefix + "conflict-cards-minimum-width")
	var top: Rect2 = a.header_panel().get_global_rect()
	_crop(get_viewport().get_texture().get_image(), Rect2(top.position.x, top.position.y, top.size.x, top.size.y + _stream.row_height() * 3.0), 2,
			"%02d-%sconflict-bar-minimum-width-2x.png" % [_step, prefix])
	var gone: DiffPanel = await _card("gone.txt")
	if gone == null:
		return false
	if not gone.side_bar_text().is_empty():
		gone.hide_conflict_changes()
	if not await _wait(func() -> bool:
		var card: DiffPanel = _stream.panel_of_file(_stream.file_of_path("gone.txt"))
		return card != null and card.card_buttons().size() == 3 and card.side_bar_text().is_empty()):
		return false
	await _settle()
	await _top_at("gone.txt", 0.0)
	gone = _stream.panel_of_file(_stream.file_of_path("gone.txt"))
	print("  gone.txt: card %.0f wide, buttons %s" % [gone.size.x, gone.card_buttons()])
	await _shot(prefix + "modify-delete-card-minimum-width")
	return true


## The popup menu open under the Changes view (Both ▾).
func _open_menu() -> ActionMenu:
	for child: Node in _view.find_children("*", "ActionMenu", true, false):
		if (child as ActionMenu).visible:
			return child as ActionMenu
	return null


## The conflict block at the cursor of `path`'s card (-1: none, or the card
## not on screen).
func _cursor_block(path: String) -> int:
	var panel: DiffPanel = _stream.panel_of_file(_stream.file_of_path(path))
	if panel == null or panel.view().cursor < 0:
		return -1
	return panel.view().row_block(panel.view().cursor)


## Typing in cards: player.gd typed in, the question a click in level.gd
## asks, Find counting the typing, Save crossing up into level.gd, side by
## side, and player.gd reverted outside under unsaved typing.
func _typing(repo: String, prefix: String) -> bool:
	var list: ChangeList = _view.list()
	var player: DiffPanel = await _card("src/player.gd")
	if player == null:
		return false
	_click(player, _changed_row(player.view()))
	if not await _wait(func() -> bool: return _stream.typing_in(player) and bool(_session.draft_status().get("ready", false))):
		return false
	_key(KEY_END)
	_type("  # tuned by hand")
	if not await _wait(func() -> bool: return _view.unsaved().is_dirty() and player.is_unsaved_shown() \
			and list.unsaved_path == "src/player.gd"):
		return false
	await _shot(prefix + "card-typing")
	var image: Image = get_viewport().get_texture().get_image()
	var header: Rect2 = player.header_panel().get_global_rect()
	_crop(image, Rect2(header.position.x, header.position.y, 520.0, header.size.y + 4.0), 2,
			"%02d-%scard-typing-dot-2x.png" % [_step, prefix])
	var rows: Rect2 = list.get_global_rect()
	var at_row: float = list.shown_row_of("src/player.gd") * list.row_height() - list.scroll_offset()
	_crop(image, Rect2(rows.position.x, rows.position.y + at_row - 4.0, rows.size.x, list.row_height() + 8.0), 2,
			"%02d-%srow-typing-dot-2x.png" % [_step, prefix])

	# A click in another card asks.
	var level: DiffPanel = await _card("src/level.gd")
	if level == null:
		return false
	_click(level, 4)
	var dialog: FormDialog = _view.unsaved().open_dialog()
	if dialog == null:
		printerr("changes_stream_screenshots: no question on a click in another card")
		get_tree().quit(1)
		return false
	_anchor = Vector2(450.0, 300.0)
	await _popup_shot(dialog, prefix + "card-question")
	_view.unsaved().answer("cancel")

	# Find counts the unsaved text.
	player = await _card("src/player.gd")
	player.view().grab_focus()
	Actions.run_action(&"diff.find")
	var bar: StreamFind = _stream.find_bar()
	bar.field().set_text("by hand")
	if not await _wait(func() -> bool: return bar.count_text() == "1/1"):
		return false
	await _shot(prefix + "find-counts-unsaved-typing")
	bar.close()

	# Save, crossing up from player.gd's first line into level.gd.
	player = await _card("src/player.gd")
	player.view().editor.place(Vector2i(0, 6))
	await _settle()
	player.view().grab_focus()
	_key(KEY_UP)
	dialog = _view.unsaved().open_dialog()
	if dialog != null:
		_view.unsaved().answer("ok")
	if not await _wait(func() -> bool:
		var card: DiffPanel = _stream.panel_of_file(_stream.file_of_path("src/level.gd"))
		return card != null and _stream.typing_in(card) and not _view.unsaved().is_dirty()):
		return false
	await _shot(prefix + "saved-and-crossed-into-level")

	# Side by side.
	player = await _card("src/player.gd")
	player.choose_mode("split")
	if not await _wait(func() -> bool:
		var card: DiffPanel = _stream.panel_of_file(_stream.file_of_path("src/player.gd"))
		return card != null and card.view().side_by_side):
		return false
	player = await _card("src/player.gd")
	_click(player, _changed_row(player.view()))
	if not await _wait(func() -> bool: return _stream.typing_in(player)):
		return false
	_key(KEY_END)
	_type(" again")
	if not await _wait(func() -> bool: return _view.unsaved().is_dirty()):
		return false
	await _shot(prefix + "side-by-side-typing")
	player.choose_mode("unified")

	# Reverted outside under the typing: the card stays, without its box.
	_write(repo, "src/player.gd", _script("Player", 50, -1))
	_session.refresh()
	if not await _wait(func() -> bool:
		var card: DiffPanel = _stream.panel_of_file(_stream.file_of_path("src/player.gd"))
		return _session.change_index("src/player.gd") < 0 and card != null and not card.disk_bar_text().is_empty()):
		return false
	player = await _card("src/player.gd")
	await _shot(prefix + "kept-card-changed-on-disk")
	image = get_viewport().get_texture().get_image()
	header = player.header_panel().get_global_rect()
	_crop(image, Rect2(header.position.x, header.position.y, minf(900.0, header.size.x), 90.0), 2,
			"%02d-%skept-card-strip-2x.png" % [_step, prefix])
	var below: Vector2 = Vector2(160.0, player.header_height() + player.card_disk_room())
	_anchor = player.header_panel().global_position + below
	player.header_menu_requested.emit(player.header_panel().get_screen_position() + below)
	await _popup_shot(_view.context_menu(), prefix + "kept-card-menu")
	_view.context_menu().hide()
	_stream.disk_action.emit(player, "reload")
	if not await _wait(func() -> bool: return not _has("src/player.gd") and not _view.unsaved().is_dirty()):
		return false
	return true


## A click on `row` of `panel`'s card: its text caret, once it holds the
## draft (asking first when another card has unsaved typing).
func _click(panel: DiffPanel, row: int) -> void:
	var view: DiffView = panel.view()
	view.grab_focus()
	view.set_text_selection(Vector2i(row, 0), Vector2i(row, 0), false)
	view.editor.pointer_selected()


func _key(keycode: Key) -> void:
	for pressed: bool in [true, false]:
		var event: InputEventKey = InputEventKey.new()
		event.keycode = keycode
		event.physical_keycode = keycode
		event.pressed = pressed
		get_viewport().push_input(event)


func _type(text: String) -> void:
	for ch: String in text:
		var event: InputEventKey = InputEventKey.new()
		event.pressed = true
		event.unicode = ch.unicode_at(0)
		event.keycode = OS.find_keycode_from_string(ch.to_upper()) if ch != " " else KEY_SPACE
		get_viewport().push_input(event)


## File `path`'s card on screen (scrolled to), once loaded.
func _card(path: String) -> DiffPanel:
	var file: int = _stream.file_of_path(path)
	_stream.scroll_to_file(file)
	if not await _wait(func() -> bool: return _stream.panel_of_file(file) != null and _ready_entry(_stream.entry_of_file(file))):
		return null
	await _settle()
	return _stream.panel_of_file(file)


func _top_at(path: String, into: float) -> void:
	_stream.set_scroll_offset(_stream.entry_top(_entry(path)) + into)
	await _wait(func() -> bool: return _top_ready())


static func _changed_row(view: DiffView) -> int:
	for row: int in view.row_count():
		if int(view.line(row).get("kind", 0)) == 2 and int(view.line(row).get("index", -1)) >= 0:
			return row
	return 0


## Whether `path` has a card (a file's index stays once it goes).
func _has(path: String) -> bool:
	var file: int = _stream.file_of_path(path)
	return file >= 0 and _stream.entry_of_file(file) >= 0


func _entry(path: String) -> int:
	return _stream.entry_of_file(_stream.file_of_path(path))


func _ready_entry(index: int) -> bool:
	return String(_stream.entry(index).get("state", "")) == "ready"


func _top_ready() -> bool:
	return _ready_entry(_stream.top_entry())


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("changes_stream_screenshots: timed out after shot %d" % _step)
			if _session != null and _stream != null:
				var paths: PackedStringArray = PackedStringArray()
				for index: int in _stream.entry_count():
					paths.append(String(_stream.entry(index).get("path", _stream.entry(index).get("name", ""))))
				printerr("  changes %d, list rows %d, cards %s, generation %d" % [_session.change_count(),
						_view.list().row_count(), paths, _session.stream_generation("changes")])
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _settle() -> void:
	for frame: int in 30:
		await get_tree().process_frame


func _shot(shot_name: String) -> void:
	await _settle()
	var image: Image = get_viewport().get_texture().get_image()
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, shot_name])
	image.save_png(path)
	_print_state(path)


func _crop(image: Image, area: Rect2, scale: int, file_name: String) -> void:
	var rect: Rect2i = Rect2i(area).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if rect.size.x <= 0 or rect.size.y <= 0:
		return
	var crop: Image = image.get_region(rect)
	crop.resize(rect.size.x * scale, rect.size.y * scale, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(file_name))


func _print_state(path: String) -> void:
	var list: ChangeList = _view.list()
	print("SHOT %s all_files=%s generation=%d top=%s selected=%s" % [path, _view.changes_all_files(),
			_session.stream_generation("changes"), String(_stream.entry(_stream.top_entry()).get("path", "")),
			list.path_at(list.cursor) if list.cursor >= 0 else "-"])
	if not _view.shows_changes_stream():
		return
	for panel: DiffPanel in _stream.shown_panels():
		var index: int = _stream.entry_of_file(_stream.file_of(panel))
		var data: Dictionary = _stream.entry(index)
		var box: String = panel.card_check().state if panel.card_check().visible else "no box"
		print("  card %s y=%.0f h=%.0f box=%s lines=%s%s" % [String(data.get("path", "")), _stream.entry_y(index),
				_stream.entry_height(index), box, panel.view().pickable, " conflicted" if bool(data.get("conflicted", false)) else ""])
		if not panel.conflict_bar_text().is_empty() or not panel.side_bar_text().is_empty():
			var cursor: int = panel.view().cursor
			var base: Button = panel.base_button()
			print("    bar [%s] side bar [%s] cursor block %d focused=%s base %s" % [panel.conflict_bar_text(), panel.side_bar_text(),
					panel.view().row_block(cursor) if cursor >= 0 else -1, panel.view().has_focus(),
					"hidden" if not base.visible else "greyed" if base.disabled else "on" if base.button_pressed else "off"])


## The window with `popup` (a separate window) drawn in at `_anchor`, and
## its submenu `beside` (a title) to its right.
func _popup_shot(popup: Window, shot_name: String, beside: String = "") -> void:
	await _settle()
	await RenderingServer.frame_post_draw
	var image: Image = get_viewport().get_texture().get_image()
	if popup.visible:
		var top: Image = popup.get_texture().get_image()
		top.convert(image.get_format())
		var at: Vector2i = Vector2i(clampi(int(_anchor.x), 0, maxi(0, image.get_width() - top.get_width())),
				clampi(int(_anchor.y), 0, maxi(0, image.get_height() - top.get_height())))
		image.blit_rect(top, Rect2i(Vector2i.ZERO, top.get_size()), at)
		if popup is ActionMenu:
			print("  items: %s" % [(popup as ActionMenu).labels(true)])
		var child: ActionMenu = (popup as ActionMenu).submenu(beside) if popup is ActionMenu and not beside.is_empty() else null
		if child != null:
			child.popup(Rect2i(Vector2i(-10000, -10000), Vector2i.ZERO))
			for frame: int in 5:
				await get_tree().process_frame
			await RenderingServer.frame_post_draw
			var sub: Image = child.get_texture().get_image()
			print("  %s: %s" % [beside, child.labels(true)])
			child.hide()
			sub.convert(image.get_format())
			var side: Vector2i = at + Vector2i(top.get_width() - 4, 0)
			side.x = clampi(side.x, 0, maxi(0, image.get_width() - sub.get_width()))
			side.y = clampi(side.y, 0, maxi(0, image.get_height() - sub.get_height()))
			image.blit_rect(sub, Rect2i(Vector2i.ZERO, sub.get_size()), side)
	else:
		printerr("changes_stream_screenshots: %s: the popup did not open" % shot_name)
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, shot_name])
	image.save_png(path)
	print("SHOT ", path)


## Scripts edited (two with "tuned"), a Markdown guide renamed, an image
## changed, notes.txt and a new file, and two lockfiles (folded).
func _build_repo(repo: String) -> void:
	for dir: String in ["src", "assets", "docs"]:
		DirAccess.make_dir_recursive_absolute(repo.path_join(dir))
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, "src/app.gd", _script("App", 60, -1))
	_write(repo, "src/config.gd", _script("Config", 40, -1))
	_write(repo, "src/player.gd", _script("Player", 50, -1))
	_write(repo, "docs/old_guide.md", "# Guide\n\nHow to play.\n")
	_write(repo, "notes.txt", "notes\n")
	_write(repo, "web/yarn.lock", "lock 1\n")
	_png(repo.path_join("assets/icon.png"), Color.RED)
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Shots", "-c", "user.email=shots@example.com", "commit", "-q", "-m", "base"])
	_write(repo, "src/app.gd", _script("App", 60, 12, true))
	_write(repo, "src/config.gd", _script("Config", 40, 8, true))
	_write(repo, "src/player.gd", _script("Player", 50, 30))
	_git(repo, ["mv", "docs/old_guide.md", "docs/guide.md"])
	_write(repo, "notes.txt", "notes\nmore notes\n")
	_write(repo, "src/level.gd", _script("Level", 60, -1))
	_write(repo, "web/yarn.lock", "lock 2\n")
	_write(repo, "Cargo.lock", "lock\n")
	_png(repo.path_join("assets/icon.png"), Color.GREEN)


func _build_conflict(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, "a.txt", _conflict_lines("a 2", "a 10"))
	_write(repo, "b.txt", "b 1\nb 2\nb 3\n")
	_write(repo, "gone.txt", "g\n")
	_write(repo, "z.txt", "z\n")
	_png(repo.path_join("logo.png"), Color(0.5, 0.5, 0.5))
	_git(repo, ["add", "."])
	_commit(repo, "base")
	_git(repo, ["checkout", "-q", "-b", "feat"])
	_png(repo.path_join("logo.png"), Color(0.2, 0.4, 0.9))
	_write(repo, "a.txt", _conflict_lines("a 2 feat", "a 10 feat"))
	_write(repo, "b.txt", "b 1\nb 2 feat\nb 3\n")
	_write(repo, "gone.txt", "g feat\n")
	_commit(repo, "feat")
	_git(repo, ["checkout", "-q", "main"])
	_write(repo, "a.txt", _conflict_lines("a 2 main", "a 10 main"))
	_write(repo, "b.txt", "b 1\nb 2 main\nb 3\n")
	_git(repo, ["rm", "-q", "gone.txt"])
	_png(repo.path_join("logo.png"), Color(0.95, 0.55, 0.15))
	_commit(repo, "main")
	_git(repo, ["-c", "user.name=Shots", "-c", "user.email=shots@example.com", "-c", "merge.conflictStyle=diff3",
			"merge", "-q", "--no-edit", "feat"])
	_git(repo, ["checkout", "--conflict=merge", "--", "b.txt"])
	_write(repo, "z.txt", "z edited\n")


static func _conflict_lines(two: String, ten: String) -> String:
	var out: PackedStringArray = PackedStringArray()
	for line: int in range(1, 13):
		out.append(two if line == 2 else ten if line == 10 else "a %d" % line)
	return "\n".join(out) + "\n"


static func _commit(repo: String, message: String) -> void:
	_git(repo, ["-c", "user.name=Shots", "-c", "user.email=shots@example.com", "commit", "-q", "-am", message])


## A GDScript class `count` lines long; from line `changed`, three lines
## edited (none when -1), the first "tuned" when `tuned`.
static func _script(class_title: String, count: int, changed: int, tuned: bool = false) -> String:
	var out: PackedStringArray = PackedStringArray(["class_name %s" % class_title, "extends Node", ""])
	for line: int in count:
		var text: String = "var value_%d: int = %d" % [line, line]
		if changed >= 0 and line >= changed and line < changed + 3:
			text = "var value_%d: int = %d  # %s" % [line, line * 10, "tuned" if tuned and line == changed else "changed"]
		out.append(text)
	return "\n".join(out) + "\n"


static func _write(repo: String, path: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join(path).get_base_dir())
	var file: FileAccess = FileAccess.open(repo.path_join(path), FileAccess.WRITE)
	file.store_string(text)
	file.close()


static func _png(path: String, color: Color) -> void:
	var image: Image = Image.create_empty(64, 48, false, Image.FORMAT_RGBA8)
	image.fill(color)
	image.save_png(path)


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
