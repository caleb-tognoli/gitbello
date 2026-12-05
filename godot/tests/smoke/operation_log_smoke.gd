extends SmokeTest
## Edit → Operation log… (UX.md Operation log). Without fixtures: how
## entries read (verb, object, chip, details) and the blocked reasons. With
## `--fixtures`, on a repository built for it: an empty log, a commit made
## outside gitbello and a branch made in the app listed newest first, the
## filter, the selected entry's refs, Restore's confirmation (Moves,
## Deletes, Local changes stay), the restore itself (logged, undone), and
## Restore greyed during a merge.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const AUTHOR: PackedStringArray = ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com"]


func run() -> void:
	_test_describe()
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("operation_log_smoke: no --fixtures, skipped the app checks")
		return
	var repo: String = fixtures.path_join("operation-log")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository opened")
	await _test_dialog(main, session, repo)
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _test_describe() -> void:
	var a: String = "a".repeat(40)
	var b: String = "b".repeat(40)
	var commit: Dictionary = {"id": 3, "time": 0, "label": "commit", "worktree": "/r",
		"refs": [{"name": "refs/heads/main", "before": a, "after": b}],
		"heads": [], "subjects": {b: "Fix login"}}
	var row: Dictionary = OperationLogDialog.describe(commit)
	expect_eq(row["verb"], "Commit", "a commit's verb")
	expect_eq(row["object"], "Fix login", "its object is the new commit's subject")
	expect_eq(row["chip"], "main", "its chip names the branch")
	var created: Dictionary = {"id": 4, "time": 0, "label": "create branch", "worktree": "/r",
		"refs": [{"name": "refs/heads/topic", "before": "", "after": a}], "heads": [], "subjects": {}}
	row = OperationLogDialog.describe(created)
	expect_eq([row["verb"], row["object"], row["chip"]], ["Branch", "topic", ""], "a new branch is its name, no chip")
	var switched: Dictionary = {"id": 5, "time": 0, "label": "checkout", "worktree": "/r", "refs": [],
		"heads": [{"worktree": "/r", "before": {"branch": "refs/heads/main"}, "after": {"detached": a}}],
		"subjects": {}}
	row = OperationLogDialog.describe(switched)
	expect_eq([row["verb"], row["object"]], ["Switch", "detached aaaaaaa"], "a checkout names what it switched to")
	expect_eq(OperationLogDialog.details(switched)[0][1], "r  main → detached aaaaaaa", "its detail row")
	var outside: Dictionary = {"id": 6, "time": 0, "label": "outside", "worktree": "/r",
		"refs": [{"name": "refs/heads/main", "before": a, "after": b},
			{"name": "refs/tags/v1", "before": "", "after": b}], "heads": [], "subjects": {b: "Fix login"}}
	row = OperationLogDialog.describe(outside)
	expect_eq(row["object"], "Outside gitbello: Fix login  +1 more", "an outside entry says so and counts the rest")
	expect_eq(OperationLogDialog.details(outside)[1], ["created", "v1  bbbbbbb", "refs/tags/v1\nbbbbbbb  Fix login"],
			"a created tag's detail row")
	expect_eq(OperationLogDialog.describe({"id": 7, "time": 0, "label": "frobnicate", "worktree": "/r",
		"refs": [], "heads": [], "subjects": {}})["verb"], "Frobnicate", "an unknown label shows as itself")
	expect_eq(OperationLogDialog.block_text({"kind": "operation", "worktree": "/r/wt-1", "operation": "merge"}),
			"Finish the operation in progress in wt-1 first", "an operation blocks")
	expect_eq(OperationLogDialog.block_text({"kind": "changes", "worktree": "/r",
		"paths": PackedStringArray(["a", "b", "c", "d"])}), "Local changes in r clash: a, b, c…", "clashing changes block")
	expect_eq(OperationLogDialog.block_text({"kind": "checked_out", "worktree": "/r/wt", "branch": "refs/heads/x"}),
			"x is checked out in wt", "a checked-out branch blocks")
	expect_eq(OperationLogDialog.block_text({"kind": "untracked", "worktree": "/r",
		"paths": PackedStringArray(["a", "b"])}), "Untracked files in r would be overwritten: a, b",
			"untracked files in the way block")
	expect_eq(OperationLogDialog.describe({"id": 8, "time": 0, "label": "auto-fetch", "worktree": "/r",
		"refs": [{"name": "refs/tags/v2", "before": "", "after": b}], "heads": [], "subjects": {}})["verb"],
			"Fetch", "an auto-fetch entry reads Fetch")


func _test_dialog(main: Main, session: RepoSession, repo: String) -> void:
	var dialog: OperationLogDialog = main.operation_log_dialog()
	var first: String = _git(repo, ["rev-parse", "main"])
	expect(Actions.run_action(&"edit.operation_log"), "Edit → Operation log… runs")
	expect(dialog.visible, "the dialog opens")
	await get_tree().create_timer(0.5).timeout
	expect(dialog.rows().is_empty(), "nothing logged yet: %s" % ", ".join(dialog.rows()))
	expect(not Actions.is_enabled(&"oplog.restore"), "Restore is greyed with nothing selected")
	expect_eq(Actions.get_action(&"oplog.restore").reason.call(), "Select an entry", "it says why")

	# A commit outside gitbello, then a branch made in the app.
	write_file(repo.path_join("a.txt"), "outside\n")
	_commit(repo, "Outside commit")
	var outside_tip: String = _git(repo, ["rev-parse", "main"])
	expect(session.create_branch("feature", "main", false) >= 0, "Create branch runs")
	expect(await wait_until(func() -> bool: return dialog.rows().size() == 2),
			"both are listed: %s" % ", ".join(dialog.rows()))
	var rows: PackedStringArray = dialog.rows()
	expect(rows[0].begins_with("Branch · feature ·"), "the branch is newest: %s" % rows[0])
	expect(rows[1].begins_with("Outside · Outside gitbello: Outside commit · main ·"),
			"the outside commit is noticed: %s" % rows[1])

	# The filter.
	var filter: LineEdit = dialog.filter_field()
	filter.text = "feature"
	filter.text_changed.emit(filter.text)
	expect_eq(dialog.rows().size(), 1, "the filter matches ref names")
	filter.text = "zzz"
	filter.text_changed.emit(filter.text)
	expect(dialog.rows().is_empty(), "no match")
	filter.text = ""
	filter.text_changed.emit(filter.text)

	# Restore to before the outside commit: main goes back, feature goes.
	var ids: Array[int] = []
	for entry: Dictionary in session.oplog_entries():
		ids.append(int(entry["id"]))
	dialog.select_entry(ids[1])
	expect_eq(dialog.selected_entry(), ids[1], "the outside entry is selected")
	expect_eq(dialog.detail_rows(), PackedStringArray(["moved · main  %s → %s" % [ShortHash.of(first), ShortHash.of(outside_tip)]]),
			"it lists the ref it moved")
	expect(Actions.is_enabled(&"oplog.restore"), "Restore is available")
	expect(Actions.run_action(&"oplog.restore"), "Restore runs")
	var confirm: ConfirmationDialog = dialog.confirmation()
	expect(await wait_until(func() -> bool: return confirm.visible and not confirm.get_ok_button().disabled),
			"the confirmation fills in")
	var lines: String = " | ".join(dialog.confirmation_lines())
	expect(lines.contains("Moves |     main %s → %s" % [ShortHash.of(outside_tip), ShortHash.of(first)]),
			"it moves main back: %s" % lines)
	expect(lines.contains("Deletes |     feature %s" % ShortHash.of(outside_tip)), "it deletes feature: %s" % lines)
	expect(lines.contains("Local changes stay"), "local changes stay")
	expect(not lines.contains("needs force"), "nothing was pushed")
	confirm.get_ok_button().pressed.emit()
	expect(await wait_until(func() -> bool: return _git(repo, ["rev-parse", "main"]) == first),
			"main is back where it was")
	expect(_git(repo, ["rev-parse", "-q", "--verify", "refs/heads/feature"]).is_empty(), "feature is gone")
	expect(await wait_until(func() -> bool: return dialog.rows().size() == 3 and dialog.rows()[0].begins_with("Restore ·")),
			"the restore is logged: %s" % ", ".join(dialog.rows()))

	# Undo the restore (its toast's Undo).
	expect(session.undo_restore() >= 0, "Undo restore runs")
	expect(await wait_until(func() -> bool: return _git(repo, ["rev-parse", "main"]) == outside_tip),
			"Undo put main back")
	expect(await wait_until(func() -> bool: return _git(repo, ["rev-parse", "feature"]) == outside_tip),
			"and feature")
	expect(await wait_until(func() -> bool: return dialog.rows().size() == 4 and dialog.rows()[0].begins_with("Undo restore ·")),
			"the undo is logged: %s" % ", ".join(dialog.rows()))
	# Chips stay on their rows when a new entry pushes them down and a
	# selected entry opens its refs (the list can draw twice in a frame).
	dialog.select_entry(ids[1])
	var chipped: int = 0
	for row: String in dialog.rows():
		if not row.split(" · ")[2].is_empty():
			chipped += 1
	for frame: int in 10:
		await get_tree().process_frame
	var painted: PackedStringArray = dialog.painted_chips()
	expect_eq(painted.size(), chipped, "one chip per row with a branch: %s" % ", ".join(painted))

	# Greyed during a merge.
	_git(repo, AUTHOR + PackedStringArray(["merge", "clash"]))
	session.refresh()
	expect(await wait_until(func() -> bool: return not String(session.operation()).is_empty()), "a merge is in progress")
	dialog.select_entry(ids[1])
	expect(not Actions.is_enabled(&"oplog.restore"), "Restore is greyed during the merge")
	expect(dialog.restore_button().disabled, "so is the dialog's button")
	expect_eq(Actions.get_action(&"oplog.restore").reason.call(), "Finish the operation in progress first",
			"it says why")
	_git(repo, ["merge", "--abort"])
	dialog.hide()


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("a.txt"), "a\n")
	_commit(repo, "First")
	_git(repo, ["switch", "-q", "-c", "clash"])
	write_file(repo.path_join("a.txt"), "clash\n")
	_commit(repo, "Clash")
	_git(repo, ["switch", "-q", "main"])


func _commit(dir: String, message: String) -> void:
	_git(dir, ["add", "-A"])
	_git(dir, AUTHOR + PackedStringArray(["commit", "-q", "-m", message]))


static func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
