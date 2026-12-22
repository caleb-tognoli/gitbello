extends SmokeTest
## Conflicts in Changes' All files cards (docs/DIFF_VIEW.md): each conflicted
## card is its resolver (the bar with the sides' names and its block count,
## no line boxes), Open resolver scrolls to the first block and stays in All
## files, F8 steps through the blocks across the conflicted cards (skipping
## the clean card, wrapping), a choice shows its strip and moves the cursor
## on (into the next conflicted card when the card has no block left), Undo
## brings the card back with the cursor on its block (also after an undo
## that failed on a held index), Show changes in a
## modify/delete card, a binary image's card holding its previews and
## buttons, a choice waiting through a refill of its card, and Show base in
## every card that has a base (a.txt's diff3 markers), greyed beside it in
## b.txt's (git's default markers);
## typing in a resolver card (F8 into another card asks), a choice in
## another card asking nothing, Both ▾ saving the card typed in first, and
## both text files resolved in the one scroll; Find across files counting
## the resolver cards' rows. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("changes_stream_conflicts_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("stream-conflicts")
	_build(repo)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready() and session.change_count() == 5), "the changes load")
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	expect(Actions.run_action(&"changes.all_files"), "All files on")
	var stream: DiffStream = view.changes_stream()
	expect(await wait_until(func() -> bool: return stream.entry_count() == 5), "a card per file")
	var a: int = stream.file_of_path("a.txt")
	var b: int = stream.file_of_path("b.txt")
	var gone: int = stream.file_of_path("gone.txt")
	var logo: int = stream.file_of_path("logo.png")
	var z: int = stream.file_of_path("z.txt")

	# The resolver in a card.
	var card_a: DiffPanel = await _card(stream, a)
	expect(await wait_until(func() -> bool:
		return card_a.conflict_bar_text().begins_with("main · feat · ") and _blocks(session, stream, a) == 2),
			"a.txt's bar: %s" % card_a.conflict_bar_text())
	expect(not card_a.view().pickable, "no line boxes on a resolver")
	expect(await wait_until(func() -> bool:
		stream.strip().invalidate()
		var flags: PackedByteArray = stream.strip().marks()["flags"]
		return Array(flags).any(func(f: int) -> bool: return f & DiffMinimap.CONFLICT != 0)),
			"the strip marks the conflict blocks")
	# Drawn in the conflict colour, as the minimap draws them.
	var conflict_mark: Color = stream.strip().get_theme_color(&"conflict_mark", DiffMinimap.THEME_TYPE)
	var marked: Array[Color] = stream.strip().bucket_colors(DiffMinimap.CONFLICT)
	expect(marked.size() == 1 and marked[0] == conflict_mark, "the strip draws a conflict block's colour: %s" % [marked])
	expect(card_a.card_check().dim, "its box dimmed as the list's")
	# A narrow card (the window at its minimum width): the bar drops the
	# sides' legend so the header fits the card with room for the path.
	var offset: int = view.split_offset
	var window: Vector2i = get_window().size
	get_window().size = Vector2i(1800, window.y)
	view.split_offset = -int(view.size.x)
	expect(await wait_until(func() -> bool: return stream.panel_of_file(a).conflict_legend_shown()),
			"the legend on a wide card: card %.0f" % stream.panel_of_file(a).size.x)
	var wide: float = stream.panel_of_file(a).size.x
	view.split_offset = int(view.size.x) - 480
	# As narrow as the card goes (fonts set its minimum: wider on Linux).
	var fits: bool = await wait_until(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(a)
		return (card != null and card.size.x < wide - 200.0 and not card.conflict_legend_shown()
				and card.header_panel().get_combined_minimum_size().x <= card.size.x))
	var narrow: DiffPanel = stream.panel_of_file(a)
	expect(fits, "a narrow card's header fits: card %.0f, header %.0f, legend %s" % [
			narrow.size.x, narrow.header_panel().get_combined_minimum_size().x, narrow.conflict_legend_shown()])
	view.split_offset = -int(view.size.x)
	expect(await wait_until(func() -> bool: return stream.panel_of_file(a).conflict_legend_shown()), "the legend back")
	view.split_offset = offset
	get_window().size = window
	# (After the narrow check: once every card has loaded, the cards no
	# longer narrow to 480 px.)
	# Find across files counts the resolvers' rows: theirs in a.txt's two
	# blocks and in b.txt's.
	session.set_stream_find("changes", "feat", {})
	expect(await wait_until(func() -> bool:
		var info: Dictionary = session.stream_find_info("changes")
		return bool(info.get("done", false)) and int(info.get("total", 0)) == 3),
			"Find counts the resolver cards: %s" % session.stream_find_info("changes"))
	session.set_stream_find("changes", "", {})
	card_a = stream.panel_of_file(a)

	# Open resolver: the first block, still in All files.
	expect(Actions.run_action(&"operation.open_resolver"), "Open resolver")
	expect(await wait_until(func() -> bool:
		return card_a.view().has_focus() and card_a.view().row_block(card_a.view().cursor) == 0),
			"the cursor on a.txt's first block")
	expect(view.changes_all_files(), "still All files")
	expect(view.has_conflict_blocks() and view.conflict_path() == "a.txt", "the actions act on a.txt")

	# F8 across the cards: a.txt's second block, b.txt's, gone.txt's top
	# and logo.png's (no blocks), then back to a.txt; z.txt is skipped.
	expect(Actions.run_action(&"conflict.next"), "F8")
	expect(await wait_until(func() -> bool: return card_a.view().row_block(card_a.view().cursor) == 1),
			"a.txt's second block")
	expect(Actions.run_action(&"conflict.next"), "F8 again")
	expect(await wait_until(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(b)
		return card != null and card.view().has_focus() and card.view().row_block(card.view().cursor) == 0),
			"into b.txt's block")
	expect(Actions.run_action(&"conflict.next"), "F8 into gone.txt")
	expect(await wait_until(func() -> bool: return stream.selected_file == gone), "gone.txt's card, its top")
	expect(Actions.run_action(&"conflict.next"), "F8 into logo.png")
	expect(await wait_until(func() -> bool: return stream.selected_file == logo), "logo.png's card, its top")
	# Its previews, sizes and Use buttons fit in its card.
	var card_logo: DiffPanel = await _card(stream, logo)
	expect(await wait_until(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(logo)
		return card != null and card.card_buttons().has("Use main") and card.image_preview().visible \
				and stream.entry_height(stream.entry_of_file(logo)) - stream.header_height() >= card.card_content_height()),
			"logo.png's card holds its previews and buttons: body %.0f, content %.0f" % [
				stream.entry_height(stream.entry_of_file(logo)) - stream.header_height(), card_logo.card_content_height()])
	expect(Actions.run_action(&"conflict.next"), "F8 wraps")
	expect(await wait_until(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(a)
		return card != null and card.view().has_focus() and card.view().row_block(card.view().cursor) == 0),
			"back to a.txt's first block")
	expect(stream.selected_file != z, "z.txt never a stop")
	# Backwards across the modify/delete card (one stop, its top) and back:
	# each step lands (an endless wait or call would fail here).
	expect(Actions.run_action(&"conflict.previous"), "Shift+F8 wraps back")
	expect(await wait_until(func() -> bool: return stream.selected_file == logo), "onto logo.png's top")
	expect(Actions.run_action(&"conflict.previous"), "Shift+F8 onto gone.txt")
	expect(await wait_until(func() -> bool: return stream.selected_file == gone), "onto gone.txt's top")
	expect(Actions.run_action(&"conflict.previous"), "Shift+F8 again")
	expect(await wait_until(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(b)
		return stream.selected_file == b and card != null and card.view().row_block(card.view().cursor) == 0),
			"back on b.txt's block")
	expect(Actions.run_action(&"conflict.next"), "F8 onto gone.txt")
	expect(await wait_until(func() -> bool: return stream.selected_file == gone), "gone.txt's top again")
	expect(Actions.run_action(&"conflict.next"), "F8 onto logo.png")
	expect(await wait_until(func() -> bool: return stream.selected_file == logo), "logo.png's top again")
	expect(Actions.run_action(&"conflict.next"), "F8 past it")
	expect(await wait_until(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(a)
		return stream.selected_file == a and card != null and card.view().row_block(card.view().cursor) == 0),
			"on to a.txt's first block, wrapping")

	# A choice: the strip, the cursor on the card's next block.
	card_a = stream.panel_of_file(a)
	expect(Actions.run_action(&"conflict.use_ours"), "Alt+O")
	expect(await wait_until(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(a)
		return card != null and _blocks(session, stream, a) == 1 and card.view().choice_undo_shown()),
			"one block left, the Used strip")
	expect(FileAccess.get_file_as_string(repo.path_join("a.txt")).contains("a 2 main\n"), "ours written")
	card_a = stream.panel_of_file(a)
	expect_eq(card_a.view().row_block(card_a.view().cursor), 0, "the cursor on the block left")

	# A choice core refuses (a block the file no longer has) says so.
	view.resolve_block(5, "ours", card_a)
	var refused: String = tr("%s changed since its conflicts were shown; check them and try again") % "a.txt"
	expect(main.toasts().toast_messages().has(refused), "a refused choice toasts: %s" % [main.toasts().toast_messages()])
	expect(_blocks(session, stream, a) == 1, "the block still there")
	main.toasts().close_all()

	# b.txt's only block: the cursor goes on to the next conflicted card.
	var card_b: DiffPanel = await _card(stream, b)
	card_b.view().grab_focus()
	card_b.view().select_only(card_b.view().find_block_header(-1, true, 0))
	expect(Actions.run_action(&"conflict.use_theirs"), "Alt+T on b.txt")
	expect(await wait_until(func() -> bool: return stream.selected_file == gone), "on to gone.txt: on %s" % stream.path_of_file(stream.selected_file))
	expect(await wait_until(func() -> bool: return not _conflicted(stream, b)), "b.txt resolved: %s" % _why(repo, "b.txt"))

	# Undo while another program holds the index: it fails and can be asked
	# for again.
	var lock: String = repo.path_join(".git/index.lock")
	write_file(lock, "")
	expect(Actions.run_action(&"conflict.undo"), "Undo with the index held")
	expect(await wait_until(func() -> bool: 
		return "|".join(main.toasts().toast_messages()).contains("index.lock")),
			"the failed undo toasts: %s" % [main.toasts().toast_messages()])
	expect(not _conflicted(stream, b) and session.last_block_choice_path() == "b.txt", "b.txt's choice still to undo")
	DirAccess.remove_absolute(lock)
	main.toasts().close_all()

	# Undo: b.txt conflicted again, its card in view with the cursor on its block.
	expect(Actions.run_action(&"conflict.undo"), "Undo the choice")
	expect(await wait_until(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(stream.file_of_path("b.txt"))
		return card != null and card.view().has_focus() and card.view().row_block(card.view().cursor) == 0),
			"b.txt's block back under the cursor")

	# Show changes in gone.txt's card.
	var card_gone: DiffPanel = await _card(stream, stream.file_of_path("gone.txt"))
	expect(await wait_until(func() -> bool: return card_gone.card_buttons().has("Show changes")),
			"gone.txt's card: %s" % [card_gone.card_buttons()])
	card_gone.card_action.emit("show_changes")
	expect(await wait_until(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(stream.file_of_path("gone.txt"))
		return card != null and not card.side_bar_text().is_empty() and card.view().row_count() > 0),
			"its changed side under the bar")
	# F8 onto it while it shows its changes: still one stop.
	card_b = await _card(stream, stream.file_of_path("b.txt"))
	card_b.view().grab_focus()
	card_b.view().select_only(card_b.view().find_block_header(-1, true, 0))
	expect(Actions.run_action(&"conflict.next"), "F8 from b.txt")
	expect(await wait_until(func() -> bool: return stream.selected_file == stream.file_of_path("gone.txt")),
			"onto gone.txt showing its changes")

	# Show base: every card.
	card_a = await _card(stream, stream.file_of_path("a.txt"))
	var rows: int = card_a.view().row_count()
	card_a.base_button().toggled.emit(true)
	expect(await wait_until(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(stream.file_of_path("a.txt"))
		return card != null and card.view().row_count() > rows and card.base_button().button_pressed),
			"a.txt shows the base")
	card_b = await _card(stream, stream.file_of_path("b.txt"))
	expect(card_b.base_button().visible and card_b.base_button().disabled and not card_b.base_button().button_pressed,
			"b.txt's default markers: Show base greyed beside it")
	card_a = await _card(stream, stream.file_of_path("a.txt"))
	card_a.base_button().toggled.emit(false)
	expect(await wait_until(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(a)
		return card != null and not card.base_button().button_pressed and card.view().row_count() == rows),
			"the base hidden again")

	# Typing in a resolver card: a.txt's first line, outside its block.
	var unsaved: UnsavedEdits = view.unsaved()
	card_a = await _card(stream, a)
	await _type(session, stream, card_a, 0, "!")
	expect(await wait_until(func() -> bool: return unsaved.is_dirty() and card_a.is_unsaved_shown()),
			"a.txt unsaved, its dot on the card")
	# F8 into another card asks first; Cancel keeps the draft in a.txt.
	card_a.view().grab_focus()
	card_a.view().select_only(card_a.view().find_block_header(-1, true, 0))
	expect(Actions.run_action(&"conflict.next"), "F8 with unsaved typing")
	expect(await wait_until(func() -> bool: return _dialog_text(unsaved).contains("|Save|Discard|a.txt")),
			"F8 into b.txt asks: %s" % _dialog_text(unsaved))
	unsaved.answer("cancel")
	expect(await wait_until(func() -> bool: return unsaved.open_dialog() == null), "Cancel closes the question")
	expect_eq(String(session.draft_status().get("slot", "")), stream.slot_of(stream.panel_of_file(a)), "a.txt keeps the draft")

	# A choice in another card asks nothing: b.txt's block, by its button.
	card_b = await _card(stream, b)
	card_b.view().block_action.emit(0, "theirs")
	expect(await wait_until(func() -> bool: return not _conflicted(stream, b)), "b.txt resolved: %s" % _why(repo, "b.txt"))
	expect(unsaved.open_dialog() == null and unsaved.is_dirty(), "no question; a.txt still unsaved")
	expect(FileAccess.get_file_as_string(repo.path_join("b.txt")).contains("b 2 feat\n"), "theirs written")

	# Both ▾ on a.txt's last block: main first; a choice in the card typed
	# in saves first. Both files are resolved in the one scroll.
	card_a = await _card(stream, a)
	card_a.view().block_action.emit(0, "both")
	var both: ActionMenu = _open_menu(view)
	expect(both != null and both.labels() == PackedStringArray(["main first", "feat first"]),
			"Both ▾: %s" % [both.labels() if both != null else PackedStringArray()])
	if both != null:
		both.press("main first")
	expect(await wait_until(func() -> bool: return _dialog_text(unsaved).contains("Save and proceed")),
			"a choice in the unsaved card asks to save: %s" % _dialog_text(unsaved))
	unsaved.answer("ok")
	expect(await wait_until(func() -> bool: return not _conflicted(stream, a), 10_000), "a.txt resolved: %s" % _why(repo, "a.txt"))
	var text_a: String = FileAccess.get_file_as_string(repo.path_join("a.txt"))
	expect(text_a.begins_with("a 1!\n") and text_a.contains("a 10 main\na 10 feat\n"), "saved, then both sides: %s" % text_a)
	expect(not unsaved.is_dirty(), "nothing unsaved")

	# Whatever failed above, nothing is left to the tests after this one: no
	# question open, no unsaved typing, All files off, the tab closed (its
	# session goes with it).
	if unsaved.open_dialog() != null:
		unsaved.answer("cancel")
	if unsaved.is_dirty():
		unsaved.discard()
	Actions.run_action(&"changes.all_files")
	expect(not Core.changes_all_files(), "All files off, saved")
	if Core.changes_all_files():
		Actions.run_action(&"changes.all_files")
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## File `file`'s card on screen, scrolled to, loaded.
func _card(stream: DiffStream, file: int) -> DiffPanel:
	stream.scroll_to_file(file)
	expect(await wait_until(func() -> bool:
		return stream.panel_of_file(file) != null and stream.card_ready(file)), "%s's card loads" % stream.path_of_file(file))
	return stream.panel_of_file(file)


## The conflict blocks card `file`'s resolver has (-1: no resolver).
static func _blocks(session: RepoSession, stream: DiffStream, file: int) -> int:
	var info: Dictionary = session.slot_diff_info(stream.slot_of_file(file))
	return int((info.get("conflict", {}) as Dictionary).get("blocks", -1))


## Types `text` at the end of the file's `line` in `panel`'s card (a click
## there first takes the draft).
func _type(session: RepoSession, stream: DiffStream, panel: DiffPanel, line: int, text: String) -> void:
	var view: DiffView = panel.view()
	if not stream.typing_in(panel):
		var row: int = -1
		for r: int in view.row_count():
			if view.editable_line(r) == line:
				row = r
				break
		expect(row >= 0, "line %d takes typing" % line)
		view.grab_focus()
		view.set_text_selection(Vector2i(row, 0), Vector2i(row, 0), false)
		view.editor.pointer_selected()
		await get_tree().process_frame
	expect(await wait_until(func() -> bool: return bool(session.draft_status().get("ready", false))), "the draft is read")
	var before: String = session.draft_line_text(line)
	view.editor.place(Vector2i(line, 0))
	view.grab_focus()
	press("End")
	type_text(text)
	expect(await wait_until(func() -> bool: return session.draft_line_text(line) == before + text, 5000),
			"typed %s: %s" % [text, session.draft_line_text(line)])


## The open popup menu under `node` (the Both ▾ menu).
static func _open_menu(node: Node) -> ActionMenu:
	for child: Node in node.find_children("*", "ActionMenu", true, false):
		if (child as ActionMenu).visible:
			return child as ActionMenu
	return null


static func _dialog_text(unsaved: UnsavedEdits) -> String:
	var dialog: FormDialog = unsaved.open_dialog()
	if dialog == null:
		return "(no question)"
	var alternative: String = dialog.alternative_button().text if dialog.alternative_button().visible else ""
	return "|".join([dialog.title, dialog.get_ok_button().text, alternative, dialog.question_text()])


## What git and the file say when a file stays conflicted.
static func _why(repo: String, path: String) -> String:
	var text: String = FileAccess.get_file_as_string(repo.path_join(path))
	return "unmerged=[%s] markers=%s" % [_git(repo, ["ls-files", "-u", "--", path]).replace("\n", "; "),
			text.contains("<<<<<<<") or text.contains(">>>>>>>")]


static func _conflicted(stream: DiffStream, file: int) -> bool:
	return stream.entry_conflicted(stream.entry_of_file(file))


## A merge of `feat` into `main` stopped on a.txt (two blocks, diff3
## markers), b.txt (one, git's default markers), gone.txt (deleted on
## main) and logo.png (a binary image both changed), with z.txt edited.
func _build(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("a.txt"), _lines("a 2", "a 10"))
	write_file(repo.path_join("b.txt"), "b 1\nb 2\nb 3\n")
	write_file(repo.path_join("gone.txt"), "g\n")
	write_file(repo.path_join("z.txt"), "z\n")
	_png(repo.path_join("logo.png"), Color(0.5, 0.5, 0.5))
	_git(repo, ["add", "."])
	_commit(repo, "base")
	_git(repo, ["checkout", "-q", "-b", "feat"])
	_png(repo.path_join("logo.png"), Color(0.2, 0.4, 0.9))
	write_file(repo.path_join("a.txt"), _lines("a 2 feat", "a 10 feat"))
	write_file(repo.path_join("b.txt"), "b 1\nb 2 feat\nb 3\n")
	write_file(repo.path_join("gone.txt"), "g feat\n")
	_commit(repo, "feat")
	_git(repo, ["checkout", "-q", "main"])
	write_file(repo.path_join("a.txt"), _lines("a 2 main", "a 10 main"))
	write_file(repo.path_join("b.txt"), "b 1\nb 2 main\nb 3\n")
	_git(repo, ["rm", "-q", "gone.txt"])
	_png(repo.path_join("logo.png"), Color(0.95, 0.55, 0.15))
	_commit(repo, "main")
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "-c", "merge.conflictStyle=diff3",
			"merge", "-q", "--no-edit", "feat"])
	_git(repo, ["checkout", "--conflict=merge", "--", "b.txt"])
	write_file(repo.path_join("z.txt"), "z edited\n")


static func _png(path: String, color: Color) -> void:
	var image: Image = Image.create_empty(64, 48, false, Image.FORMAT_RGBA8)
	image.fill(color)
	image.save_png(path)


static func _lines(two: String, ten: String) -> String:
	var out: PackedStringArray = PackedStringArray()
	for line: int in range(1, 13):
		out.append(two if line == 2 else ten if line == 10 else "a %d" % line)
	return "\n".join(out) + "\n"


static func _commit(repo: String, message: String) -> void:
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-am", message])


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
