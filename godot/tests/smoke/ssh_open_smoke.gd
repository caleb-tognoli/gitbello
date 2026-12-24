extends SmokeTest
## Files of a repository on an SSH host opened in apps (docs/SSH.md, Opening
## files in apps), through the stand-in: Open hands the app a copy on this
## computer from the Changes diff, the Files view and the ignore rules window,
## and a read-only one of a commit's version; what the app saves lands on the
## host without a toast; a file changed there too asks with Overwrite, whose
## Undo is Edit → Undo's; a save with the host down waits in a toast and goes
## out once it is back; Open is greyed meanwhile. The default app is replaced
## by a recorder.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const HOST: String = "box.standin"

var _opened: PackedStringArray = PackedStringArray()


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("ssh_open_smoke: no --fixtures, skipped")
		return
	Core.enable_ssh_stand_in()
	var opener: Callable = RepoOps.opener
	RepoOps.opener = func(path: String) -> Error:
		_opened.append(path)
		return OK
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	while main.tab_count() > 0:
		main.close_tab(0)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo("ssh://" + HOST + _host_path(fixtures.path_join("repo-1")))
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	expect(await wait_until(func() -> bool: return page.session.change_index("app.txt") >= 0), "Changes lists app.txt")
	changes.list().select_only(page.session.change_index("app.txt"))
	expect(await wait_until(func() -> bool: return changes.diff_view().row_count() > 0), "its diff shows")
	var file: String = fixtures.path_join("repo-1/app.txt")
	var before: String = FileAccess.get_file_as_string(file)
	main.toasts().close_all()

	# Open: a copy here, with the host's bytes.
	expect(await _open(&"diff.open_file"), "Open opens the host's file")
	var copy: String = _opened[-1] if not _opened.is_empty() else ""
	expect(not copy.contains("://") and copy.get_file() == "app.txt", "as a copy on this computer: %s" % copy)
	expect_eq(FileAccess.get_file_as_string(copy), before, "with the host's text")

	# The same file from the Files view: the same copy.
	page.show_view(WorktreeView.View.FILES)
	page.active_view().files_view().open_file("app.txt", true)
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"diff.open_file")), "Files shows it")
	expect(await _open(&"diff.open_file"), "Open opens it from Files")
	expect_eq(_opened[-1], copy, "as the same copy")
	page.show_view(WorktreeView.View.CHANGES)

	# A save goes to the host.
	_write(copy, before + "from the app\n")
	expect(await _lands(file, before + "from the app\n"), "a save lands on the host")
	expect(await wait_until(func() -> bool: return Core.host_copies().is_empty()), "nothing is left to send")
	expect_eq(main.toasts().toast_count(), 0, "without a toast: %s" % [main.toasts().toast_texts()])

	# Changed in both places.
	_write(file, "from elsewhere\n")
	_write(copy, "from the app again\n")
	expect(await wait_until(func() -> bool: return "app.txt changed on " + HOST in main.toasts().toast_texts()),
			"a file changed there too asks: %s" % [main.toasts().toast_texts()])
	expect_eq(main.toasts().fix_labels(), PackedStringArray(["Overwrite", "Discard"]), "Overwrite or Discard")
	expect_eq(FileAccess.get_file_as_string(file), "from elsewhere\n", "nothing was written")
	main.toasts().press_fix("Overwrite")
	expect(await wait_until(func() -> bool: return "Overwrote app.txt on " + HOST in main.toasts().toast_texts()),
			"Overwrite says so: %s" % [main.toasts().toast_texts()])
	expect_eq(FileAccess.get_file_as_string(file), "from the app again\n", "and writes it")
	expect(Actions.get_action(&"edit.undo").dynamic_label.call() == "Undo overwrite", "Edit → Undo names it")
	Actions.run_action(&"edit.undo")
	expect(await _lands(file, "from elsewhere\n"), "Undo puts the host's text back")
	expect(await wait_until(func() -> bool: return main.toasts().toast_texts() \
			== PackedStringArray(["app.txt changed on " + HOST])), "and asks again: %s" % [main.toasts().toast_texts()])
	main.toasts().press_fix("Discard")
	expect(await wait_until(func() -> bool: return "Discarded the unsent save of app.txt" in main.toasts().toast_texts()),
			"Discard says so: %s" % [main.toasts().toast_texts()])
	main.toasts().close_all()

	# The host is down: the save waits, and Open is greyed.
	_opened.clear()
	expect(await _open(&"diff.open_file"), "a discarded copy is not opened again")
	copy = _opened[-1] if not _opened.is_empty() else copy
	expect_eq(FileAccess.get_file_as_string(copy), "from elsewhere\n", "a fresh one is")
	Core.set_ssh_stand_in_down(HOST, true)
	page.session.refresh()
	expect(await wait_until(func() -> bool: return not page.disconnected_host().is_empty()), "the host is down")
	for id: StringName in [&"diff.open_file", &"search.open_file", &"definition.open_file", OpenWith.OTHER_APP]:
		expect_eq(Actions.disabled_reason(id), "Disconnected from " + HOST, "%s is greyed" % id)
	_write(copy, "while it was away\n")
	expect(await wait_until(func() -> bool: return "1 file waiting for " + HOST in main.toasts().toast_texts()),
			"a save waits in a toast: %s" % [main.toasts().toast_texts()])
	Core.set_ssh_stand_in_down(HOST, false)
	main.toasts().press_fix("Retry")
	expect(await wait_until(func() -> bool: return "Sent app.txt to " + HOST in main.toasts().toast_texts()),
			"it goes out once the host is back: %s" % [main.toasts().toast_texts()])
	expect_eq(FileAccess.get_file_as_string(file), "while it was away\n", "to the host's file")

	# A commit's version is read-only.
	page.disconnected_bar().retry()
	expect(await wait_until(func() -> bool: return page.disconnected_host().is_empty()), "the tab is back")
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	expect(await wait_until(func() -> bool: return page.history().commit_list().row_count() > 0), "the commits load")
	page.history().commit_list().select_only(0)
	expect(await wait_until(func() -> bool: return details.files().row_count() > 0), "a commit's files load")
	details.files().select_only(0)
	expect(await wait_until(func() -> bool:
		return String(page.session.commit_diff_info().get("path", "")) == details.files().path_at(0)), "its diff loads")
	expect(await _open(&"diff.open_file"), "Open opens the commit's version")
	expect(_opened[-1].replace("\\", "/").contains("/versions/") and FileAccess.get_read_only_attribute(_opened[-1]) \
			if OS.get_name() == "Windows" else _opened[-1].contains("/versions/"), "read-only: %s" % _opened[-1])

	# An ignore file on the host.
	page.show_view(WorktreeView.View.CHANGES)
	Actions.run_action(&"repo.ignore_rules")
	var dialog: IgnoreRulesDialog = main.ignore_rules_dialog() as IgnoreRulesDialog
	expect(await wait_until(func() -> bool: return page.session.ignore_sources().size() >= 3), "the ignore rules load")
	await get_tree().process_frame
	var sources: Array[Dictionary] = page.session.ignore_sources()
	for index: int in sources.size():
		if bool(sources[index]["exists"]) and not IgnoreSourceChip.host_of(sources[index]).is_empty():
			var count: int = _opened.size()
			dialog.open_source(index)
			expect(await wait_until(func() -> bool: return _opened.size() > count), "Open file opens an ignore file")
			expect(not _opened[-1].contains("://"), "as a copy: %s" % _opened[-1])
			break
	dialog.hide()

	_write(file, before)
	RepoOps.opener = opener
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _open(id: StringName) -> bool:
	var count: int = _opened.size()
	return Actions.run_action(id) and await wait_until(func() -> bool: return _opened.size() > count)


## Whether the host's file gets `text`, read a few times a second: read each
## frame, it would be open whenever the stand-in replaces it.
func _lands(file: String, text: String) -> bool:
	for attempt: int in 60:
		if FileAccess.get_file_as_string(file) == text:
			return true
		await get_tree().create_timer(0.3).timeout
	return false


static func _write(path: String, text: String) -> void:
	var out: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	if out != null:
		out.store_string(text)
		out.close()


## `path` as the stand-in's host sees it: Git Bash's `/c/…` on Windows.
static func _host_path(path: String) -> String:
	var slashed: String = path.replace("\\", "/")
	if slashed.length() > 1 and slashed[1] == ":":
		return "/" + slashed[0].to_lower() + slashed.substr(2)
	return slashed
