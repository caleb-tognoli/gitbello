extends SmokeTest
## Shelving lines: Shelve… on the checked files takes only the ticked lines of a partly
## ticked file, and "Shelve lines…" in the Changes diff's menu shelves the
## lines the selection touches; restoring puts them back onto the lines left.
## Builds its own repository in the fixtures folder. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const BASE: String = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"
const EDITED: String = "1\ntwo\n3\n4\n5\n6\n7\n8\nnine\n10\n"


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("shelve_lines_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("shelve-lines")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.change_count() == 2), "f.txt and g.txt changed")
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	var diff: DiffView = view.diff_view()
	var ops: RepoOps = page.ops()
	var form: FormDialog = ops.form()

	# Untick line 9 of f.txt, then shelve what is ticked.
	session.select_change("f.txt", false)
	expect(await wait_until(func() -> bool: return _row(diff, "nine") >= 0), "f.txt's diff shows")
	session.pick_lines(_lines(diff, ["9", "nine"]), false)
	expect(await wait_until(func() -> bool: return String(session.change_rows(0, 1)[0].get("pick", "")) == "partial"),
			"f.txt is partly ticked")
	expect(Actions.run_action(&"changes.shelve"), "Shelve… runs on the checked files")
	expect(await wait_until(func() -> bool: return form.visible), "it asks for a name")
	(form.field("name") as LineEdit).text = "ticked"
	expect(form.submit(), "the form submits")
	expect(await wait_until(func() -> bool: return session.change_count() == 1 and session.shelves().size() == 1),
			"g.txt went whole and f.txt stays changed: %d changes" % session.change_count())
	expect_eq(read_file(repo.path_join("f.txt")), "1\n2\n3\n4\n5\n6\n7\n8\nnine\n10\n", "only the ticked line left f.txt")
	expect_eq(read_file(repo.path_join("g.txt")), "g\n", "g.txt is back to the last commit")
	expect_eq(String(session.change_rows(0, 1)[0].get("pick", "")), "none", "the line left stays unticked")

	# Shelve lines… on the line left, from the diff's menu.
	session.select_change("f.txt", false)
	expect(await wait_until(func() -> bool: return _row(diff, "nine") >= 0 and _row(diff, "two") < 0),
			"the diff shows the line left")
	var removed: int = _row(diff, "9")
	var added: int = _row(diff, "nine")
	diff.select_lines(mini(removed, added), maxi(removed, added))
	expect(Actions.is_enabled(&"changes.shelve_lines"), "Shelve lines… is enabled with lines selected")
	expect(&"changes.shelve_lines" in Menus.diff([&"changes.shelve_lines"]), "the diff's menu lists it")
	expect(Actions.run_action(&"changes.shelve_lines"), "Shelve lines… runs")
	expect(await wait_until(func() -> bool: return form.visible), "it asks for a name")
	expect_eq((form.field("name") as LineEdit).text, "Lines of f.txt", "named after the file")
	expect(form.submit(), "the form submits")
	expect(await wait_until(func() -> bool: return session.change_count() == 0 and session.shelves().size() == 2),
			"the last lines were shelved")
	expect_eq(read_file(repo.path_join("f.txt")), BASE, "f.txt is back to the last commit")

	# Restore both: the older one goes onto the lines the newer one brought back.
	for shelf_name: String in ["Lines of f.txt", "ticked"]:
		var job: int = ops.restore_shelf(_shelf(session, shelf_name))
		expect(await _job_ok(session, job), "restoring %s works" % shelf_name)
	expect_eq(read_file(repo.path_join("f.txt")), EDITED, "every line is back")
	expect_eq(read_file(repo.path_join("g.txt")), "g2\n", "g.txt is back")

	# A new file's lines cannot be shelved on their own.
	write_file(repo.path_join("new.txt"), "one\ntwo\n")
	expect(await wait_until(func() -> bool: return session.change_index("new.txt") >= 0), "new.txt shows")
	session.select_change("new.txt", false)
	expect(await wait_until(func() -> bool: return _row(diff, "one") >= 0), "new.txt's diff shows")
	diff.select_lines(_row(diff, "one"), _row(diff, "one"))
	expect(not Actions.is_enabled(&"changes.shelve_lines"), "Shelve lines… is off for a new file")
	expect(not Actions.disabled_reason(&"changes.shelve_lines").is_empty(), "and says why")
	main.queue_free()


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("f.txt"), BASE)
	write_file(repo.path_join("g.txt"), "g\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "base"])
	write_file(repo.path_join("f.txt"), EDITED)
	write_file(repo.path_join("g.txt"), "g2\n")


## The first row whose changed line reads `text`, or -1.
static func _row(diff: DiffView, text: String) -> int:
	return _row_and_line(diff, text).x


## The row and diff line index of the changed line reading `text` (either
## side of a side-by-side row), or -1s.
static func _row_and_line(diff: DiffView, text: String) -> Vector2i:
	for row: int in diff.row_count():
		var data: Dictionary = diff.row_data(row)
		for side: Dictionary in [data, data.get("left", {}), data.get("right", {})]:
			if int(side.get("kind", -1)) in [DiffView.KIND_ADDED, DiffView.KIND_REMOVED] 					and String(side.get("text", "")) == text:
				return Vector2i(row, int(side.get("index", -1)))
	return Vector2i(-1, -1)


## The diff line indices of the changed lines reading one of `texts`.
static func _lines(diff: DiffView, texts: Array[String]) -> PackedInt32Array:
	var out: PackedInt32Array = PackedInt32Array()
	for text: String in texts:
		var found: Vector2i = _row_and_line(diff, text)
		if found.y >= 0:
			out.append(found.y)
	return out


func _shelf(session: RepoSession, shelf_name: String) -> Dictionary:
	for shelf: Dictionary in session.shelves():
		if String(shelf.get("name", "")) == shelf_name:
			return shelf
	return {}


func _job_ok(session: RepoSession, job: int) -> bool:
	if job < 0:
		return false
	var done: Array[bool] = [false, false]
	var on_finished: Callable = func(id: int, _label: String, ok: bool, _error: Dictionary) -> void:
		if id == job:
			done[0] = true
			done[1] = ok
	session.job_finished.connect(on_finished)
	await wait_until(func() -> bool: return done[0])
	session.job_finished.disconnect(on_finished)
	return done[1]


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
