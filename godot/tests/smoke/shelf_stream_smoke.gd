extends SmokeTest
## A shelf's All files mode (docs/UX.md Shelves): off by default, the shelf
## files header's menu, the action turning it on (saved, back in a new
## window), the list moving the stream and the stream moving the list, Find
## counting across the shelved files (tracked, staged and untracked), F7
## going on into the next file, a card header's file menu, Collapse all and
## Expand all, and off again. Builds its own repository with one shelf:
## a.txt and b.txt edited, s.txt staged and u.txt untracked, 60 lines each
## with one "needle". Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
## The shelved files, in the list's order.
const FILES: PackedStringArray = ["a.txt", "b.txt", "s.txt", "u.txt"]


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("shelf_stream_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("shelf-stream")
	_build_repo(repo)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready() and session.shelves().size() == 1),
			"the repository and its shelf load")
	expect(Actions.run_action(&"view.shelves"), "Shelves opens")
	var view: ChangesView = page.changes()
	var files: ShelfFileList = view.shelf_files()
	view.shelf_band().select_shelf(String(session.shelves()[0]["oid"]))
	expect(await wait_until(func() -> bool: return files.row_count() == FILES.size()), "the shelf's four files list")
	expect(not view.shelf_all_files(), "one file is the default")
	expect(view.diff_panel().is_visible_in_tree(), "the diff panel shows")
	expect(not Actions.is_enabled(&"shelf.collapse_all"), "Collapse all waits for All files")

	# The files header's menu: none in one-file mode as a list.
	view.shelf_files_header().context_menu_requested.emit(Vector2(10, 10))
	var header_menu: ActionMenu = view.shelf_files_header_menu()
	expect(not header_menu.visible, "one file as a list: no header menu")

	# On: every shelved file in one scroll.
	expect(Actions.run_action(&"shelf.all_files"), "All files runs")
	expect(Core.shelf_all_files(), "saved on")
	view.shelf_files_header().context_menu_requested.emit(Vector2(10, 10))
	expect(header_menu.visible, "All files: a right-click on the files header opens its menu")
	expect_eq(header_menu.action_ids(), [&"shelf.collapse_all", &"shelf.expand_all"] as Array[StringName],
			"the cards' Collapse all and Expand all, no view toggles")
	header_menu.hide()
	var stream: DiffStream = view.shelf_stream()
	expect(stream.is_visible_in_tree() and not view.diff_panel().is_visible_in_tree(), "the stream takes the diff's place")
	expect(await wait_until(func() -> bool: return stream.entry_count() == FILES.size()), "a card per file")
	expect_eq(_paths(stream), FILES, "in the list's order")
	expect(await wait_until(func() -> bool: return _top_ready(stream)), "the top card loads")
	expect(Actions.is_enabled(&"diff.find") and Actions.is_enabled(&"diff.next_change"), "Find and F7 run on the stream")

	# List → stream.
	files.choose_path("s.txt")
	var s_entry: int = stream.entry_of_file(stream.file_of_path("s.txt"))
	expect(await wait_until(func() -> bool: return stream.top_entry() == s_entry), "selecting s.txt puts its card at the top once the cards below it load: top %d" % stream.top_entry())
	# Stream → list.
	stream.set_scroll_offset(stream.entry_top(stream.entry_of_file(stream.file_of_path("b.txt"))) + 4.0)
	expect(await wait_until(func() -> bool: return files.path_at(files.cursor) == "b.txt"),
			"scrolling to b.txt's card selects it: %s" % files.path_at(files.cursor))

	# Find across the files, the untracked one included.
	stream.set_scroll_offset(0.0)
	files.choose_path("a.txt")
	expect(await wait_until(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(stream.file_of_path("a.txt"))
		return card != null and card.view().row_count() > 0), "a.txt's card shows")
	var top: DiffPanel = stream.panel_of_file(stream.file_of_path("a.txt"))
	top.view().grab_focus()
	press("Ctrl+F")
	await get_tree().process_frame
	var bar: StreamFind = stream.find_bar()
	expect(bar.is_open(), "Ctrl+F in a card opens the stream's Find bar")
	bar.field().set_text("needle")
	expect(await wait_until(func() -> bool: return bar.count_text() == "1/%d" % FILES.size(), 30_000),
			"the count covers every file: %s" % bar.count_text())
	for _i: int in FILES.size() - 1:
		Actions.run_action(&"diff.find_next")
	expect(await wait_until(func() -> bool:
		return bar.count_text() == "%d/%d" % [FILES.size(), FILES.size()] and not stream.has_pending()),
			"F3 reaches the last: %s" % bar.count_text())
	expect_eq(_path(stream, bar.current_file()), "u.txt", "in the untracked file")
	bar.close()

	# F7 from a.txt's change into the next files.
	stream.set_scroll_offset(0.0)
	await get_tree().process_frame
	var visited: PackedStringArray = PackedStringArray()
	for i: int in 4:
		var before: Dictionary = stream.last_change_stop().duplicate()
		Actions.run_action(&"diff.next_change")
		expect(await wait_until(func() -> bool:
			var now: Dictionary = stream.last_change_stop()
			return not now.is_empty() and now != before, 10_000), "F7 moves (%d)" % i)
		visited.append(_path(stream, int(stream.last_change_stop().get("file", -1))))
	expect_eq(visited, FILES, "F7 goes from file to file")

	# A card header's menu: the file's, its row selected.
	files.choose_path("b.txt")
	expect(await wait_until(func() -> bool: return stream.panel_of_file(stream.file_of_path("b.txt")) != null),
			"b.txt's card shows")
	var b_panel: DiffPanel = stream.panel_of_file(stream.file_of_path("b.txt"))
	files.choose_path("a.txt")
	b_panel.header_menu_requested.emit(Vector2(20, 20))
	expect(view.context_menu().visible, "a card header's right-click opens the file menu")
	expect(&"shelf.restore_file" in view.context_menu().action_ids(), "with Restore file")
	expect_eq(files.path_at(files.cursor), "b.txt", "its file selected")
	view.context_menu().hide()

	# Collapse all and Expand all.
	expect(Actions.run_action(&"shelf.collapse_all"), "Collapse all runs")
	expect(await wait_until(func() -> bool: return _all_collapsed(stream, true)), "every card collapses")
	expect(Actions.run_action(&"shelf.expand_all"), "Expand all runs")
	expect(await wait_until(func() -> bool: return _all_collapsed(stream, false)), "every card opens")

	# Changes shows its own diff, not the stream.
	expect(Actions.run_action(&"view.changes"), "Changes opens")
	await get_tree().process_frame
	expect(not stream.is_visible_in_tree(), "the shelf's stream hides in Changes")

	# A new window brings the mode back.
	main.queue_free()
	await get_tree().process_frame
	var again: Main = MAIN.instantiate() as Main
	add_child(again)
	await get_tree().process_frame
	var page2: RepoTab = again.open_repo(repo)
	expect(await wait_until(func() -> bool: return page2.session.is_ready() and page2.session.shelves().size() == 1),
			"the repository loads again")
	expect(Actions.run_action(&"view.shelves"), "Shelves opens again")
	var view2: ChangesView = page2.changes()
	expect(view2.shelf_all_files(), "All files mode is back")
	view2.shelf_band().select_shelf(String(page2.session.shelves()[0]["oid"]))
	expect(await wait_until(func() -> bool: return view2.shelf_stream().entry_count() == FILES.size()), "with its cards")

	# A file chosen in the same frame All files turns on keeps its
	# selection, its card at the top.
	var files2: ShelfFileList = view2.shelf_files()
	expect(await wait_until(func() -> bool: return files2.row_count() == FILES.size()), "the shelf's files list")
	files2.choose_path("a.txt")
	expect(Actions.run_action(&"shelf.all_files"), "off")
	expect(Actions.run_action(&"shelf.all_files"), "on again")
	expect(files2.choose_path("s.txt"), "s.txt chosen in the same frame")
	var stream2: DiffStream = view2.shelf_stream()
	expect(await wait_until(func() -> bool:
		return stream2.entry_count() == FILES.size() and _top_ready(stream2)), "the cards load")
	for frame: int in 10:
		await get_tree().process_frame
	expect_eq(files2.path_at(files2.cursor), "s.txt", "the file chosen with the toggle stays selected")
	expect_eq(stream2.top_entry(), stream2.entry_of_file(stream2.file_of_path("s.txt")), "its card at the top")

	# Off: one file as before.
	expect(Actions.run_action(&"shelf.all_files"), "All files runs again")
	expect(not Core.shelf_all_files(), "saved off")
	expect(view2.diff_panel().is_visible_in_tree() and not view2.shelf_stream().is_visible_in_tree(), "the panel is back")
	expect(await wait_until(func() -> bool: return view2.diff_panel().view().row_count() > 0), "with the file's diff")
	again.queue_free()
	await get_tree().process_frame


static func _top_ready(stream: DiffStream) -> bool:
	return String(stream.entry(stream.top_entry()).get("state", "")) == "ready"


static func _path(stream: DiffStream, file: int) -> String:
	return String(stream.entry(stream.entry_of_file(file)).get("path", ""))


static func _paths(stream: DiffStream) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for index: int in stream.entry_count():
		out.append(String(stream.entry(index).get("path", "")))
	return out


static func _all_collapsed(stream: DiffStream, collapsed: bool) -> bool:
	for index: int in stream.entry_count():
		var data: Dictionary = stream.entry(index)
		if String(data.get("kind", "")) == "file" and bool(data.get("collapsed", false)) != collapsed:
			return false
	return true


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Smoke"])
	_git(repo, ["config", "user.email", "smoke@example.com"])
	for base: String in ["a", "b", "c"]:
		write_file(repo.path_join(base + ".txt"), _lines(base, -1))
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", "base"])
	write_file(repo.path_join("a.txt"), _lines("a", 10))
	write_file(repo.path_join("b.txt"), _lines("b", 30))
	write_file(repo.path_join("s.txt"), _lines("s", 50))
	_git(repo, ["add", "s.txt"])
	write_file(repo.path_join("u.txt"), _lines("u", 50))
	_git(repo, ["stash", "push", "-q", "--include-untracked", "-m", "gitbello-shelf: main: Work"])


## 60 lines of file `base`; from line `changed`, three lines edited, the
## first with a needle (none when -1).
static func _lines(base: String, changed: int) -> String:
	var out: PackedStringArray = PackedStringArray()
	for line: int in 60:
		var text: String = "%s line %d" % [base, line]
		if changed >= 0 and line >= changed and line < changed + 3:
			text += " needle" if line == changed else " edited"
		out.append(text)
	return "\n".join(out) + "\n"


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
