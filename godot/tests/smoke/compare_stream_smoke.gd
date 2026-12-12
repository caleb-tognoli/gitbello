extends SmokeTest
## Compare's All files mode (docs/COMPARE.md): off by default, the files
## header's menu, the action turning it on (saved, back in a new window),
## the list moving the stream and the stream moving the list, a focused
## commit's own cards and back to All changes, Find counting across the
## files, F7 going on into the next file, a card header's file menu,
## Collapse all and Expand all, and off again. Builds its own repository:
## `topic` changes a.txt and b.txt, then c.txt and adds n.txt, each change
## with one "needle"; `main` moved on (d.txt) after the fork. Skipped
## without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
## The files topic changed since the fork, in the list's order.
const FILES: PackedStringArray = ["a.txt", "b.txt", "c.txt", "n.txt"]


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("compare_stream_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("compare-stream")
	_build_repo(repo)
	var second: String = _git(repo, ["rev-parse", "topic"])

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository loads")
	var worktree: WorktreeView = page.active_view()
	var compare: CompareView = worktree.compare()
	var files: CompareFileList = compare.file_list()
	worktree.open_compare("main", "topic", false)
	expect(await wait_until(func() -> bool: return files.row_count() == FILES.size()), "main ⇄ topic lists four files")
	expect(not compare.all_files(), "one file is the default")
	expect(compare.diff_panel().is_visible_in_tree(), "the diff panel shows")
	expect(not Actions.is_enabled(&"compare.collapse_all"), "Collapse all waits for All files")

	# The files header's menu: none in one-file mode as a list.
	compare.list_header().context_menu_requested.emit(Vector2(10, 10))
	var header_menu: ActionMenu = compare.files_header_menu()
	expect(not header_menu.visible, "one file as a list: no header menu")

	# On: every file in one scroll.
	expect(Actions.run_action(&"compare.all_files"), "All files runs")
	expect(Core.compare_all_files(), "saved on")
	expect(compare.all_files(), "Compare in All files mode")
	compare.list_header().context_menu_requested.emit(Vector2(10, 10))
	expect(header_menu.visible, "All files: a right-click on the files header opens its menu")
	expect_eq(header_menu.action_ids(), [&"compare.collapse_all", &"compare.expand_all"] as Array[StringName],
			"the cards' Collapse all and Expand all, no view toggles")
	header_menu.hide()
	var stream: DiffStream = compare.stream()
	expect(stream.is_visible_in_tree() and not compare.diff_panel().is_visible_in_tree(), "the stream takes the diff's place")
	expect(await wait_until(func() -> bool: return stream.entry_count() == FILES.size()), "a card per file")
	expect(await wait_until(func() -> bool: return _top_ready(stream)), "the top card loads")
	expect(Actions.is_enabled(&"diff.find") and Actions.is_enabled(&"diff.next_change"), "Find and F7 run on the stream")

	# List → stream.
	files.select_only(session.compare_file_index("c.txt"))
	var c_entry: int = stream.entry_of_file(stream.file_of_path("c.txt"))
	expect(await wait_until(func() -> bool: return stream.top_entry() == c_entry), "selecting c.txt puts its card at the top")
	# Stream → list.
	stream.set_scroll_offset(stream.entry_top(stream.entry_of_file(stream.file_of_path("b.txt"))) + 4.0)
	expect(await wait_until(func() -> bool: return files.path_at(files.cursor) == "b.txt"),
			"scrolling to b.txt's card selects it: %s" % files.path_at(files.cursor))

	# A focused commit: its own files' cards, then All changes again.
	compare.focus_commit(second)
	expect(await wait_until(func() -> bool: return stream.entry_count() == 2), "the second commit's two cards")
	expect_eq(_paths(stream), PackedStringArray(["c.txt", "n.txt"]), "c.txt and n.txt")
	compare.focus_commit("")
	expect(await wait_until(func() -> bool: return stream.entry_count() == FILES.size()), "All changes' cards come back")
	expect(await wait_until(func() -> bool: return _top_ready(stream)), "and load")

	# Find across the files.
	stream.set_scroll_offset(0.0)
	files.select_only(0)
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
	expect_eq(_path(stream, bar.current_file()), "a.txt", "the first match is a.txt's")
	Actions.run_action(&"diff.find_next")
	expect(await wait_until(func() -> bool: return bar.count_text() == "2/%d" % FILES.size() and not stream.has_pending()),
			"F3 goes on: %s" % bar.count_text())
	expect_eq(_path(stream, bar.current_file()), "b.txt", "into b.txt")
	bar.close()

	# F7 from a.txt's change into the next file.
	stream.set_scroll_offset(0.0)
	await get_tree().process_frame
	var visited: PackedStringArray = PackedStringArray()
	for i: int in 6:
		var before: Dictionary = stream.last_change_stop().duplicate()
		Actions.run_action(&"diff.next_change")
		expect(await wait_until(func() -> bool:
			var now: Dictionary = stream.last_change_stop()
			return not now.is_empty() and now != before, 10_000), "F7 moves (%d)" % i)
		var path: String = _path(stream, int(stream.last_change_stop().get("file", -1)))
		if visited.is_empty() or visited[visited.size() - 1] != path:
			visited.append(path)
	expect(_in_turn(visited) and visited.size() > FILES.size(), "F7 goes from file to file and around: %s" % ", ".join(visited))

	# A card header's menu: the file's, its row selected.
	files.select_only(session.compare_file_index("b.txt"))
	expect(await wait_until(func() -> bool: return stream.panel_of_file(stream.file_of_path("b.txt")) != null),
			"b.txt's card shows")
	var b_panel: DiffPanel = stream.panel_of_file(stream.file_of_path("b.txt"))
	files.select_only(0)
	b_panel.header_menu_requested.emit(Vector2(20, 20))
	expect(compare.file_menu().visible, "a card header's right-click opens the file menu")
	expect(&"compare.restore_left" in compare.file_menu().action_ids(), "with Restore")
	expect_eq(files.path_at(files.cursor), "b.txt", "its file selected")
	compare.file_menu().hide()

	# Collapse all and Expand all.
	expect(Actions.run_action(&"compare.collapse_all"), "Collapse all runs")
	expect(await wait_until(func() -> bool: return _all_collapsed(stream, true)), "every card collapses")
	expect(Actions.run_action(&"compare.expand_all"), "Expand all runs")
	expect(await wait_until(func() -> bool: return _all_collapsed(stream, false)), "every card opens")

	# A new window brings the mode back.
	main.queue_free()
	await get_tree().process_frame
	var again: Main = MAIN.instantiate() as Main
	add_child(again)
	await get_tree().process_frame
	var page2: RepoTab = again.open_repo(repo)
	expect(await wait_until(func() -> bool: return page2.session.is_ready()), "the repository loads again")
	var compare2: CompareView = page2.active_view().compare()
	expect(compare2.all_files(), "All files mode is back")
	page2.active_view().open_compare("main", "topic", false)
	expect(await wait_until(func() -> bool: return compare2.stream().entry_count() == FILES.size()), "with its cards")

	# Off: one file as before.
	expect(Actions.run_action(&"compare.all_files"), "All files runs again")
	expect(not Core.compare_all_files(), "saved off")
	expect(compare2.diff_panel().is_visible_in_tree() and not compare2.stream().is_visible_in_tree(), "the panel is back")
	expect(await wait_until(func() -> bool: return compare2.diff_panel().view().row_count() > 0), "with the file's diff")
	again.queue_free()
	await get_tree().process_frame


## Whether `visited` steps through FILES one after another, wrapping.
static func _in_turn(visited: PackedStringArray) -> bool:
	for i: int in range(1, visited.size()):
		if FILES.find(visited[i]) != (FILES.find(visited[i - 1]) + 1) % FILES.size():
			return false
	return not visited.is_empty()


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
	for base: String in ["a", "b", "c", "d"]:
		write_file(repo.path_join(base + ".txt"), _lines(base, -1))
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", "base"])
	_git(repo, ["checkout", "-q", "-b", "topic"])
	for base: String in ["a", "b"]:
		write_file(repo.path_join(base + ".txt"), _lines(base, 20))
	_git(repo, ["commit", "-q", "-am", "edit a and b"])
	write_file(repo.path_join("c.txt"), _lines("c", 30))
	write_file(repo.path_join("n.txt"), "new file\nwith a needle\n")
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", "edit c, add n"])
	_git(repo, ["checkout", "-q", "main"])
	write_file(repo.path_join("d.txt"), _lines("d", 10))
	_git(repo, ["commit", "-q", "-am", "main moves on"])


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
