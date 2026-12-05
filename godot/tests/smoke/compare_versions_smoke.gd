extends SmokeTest
## Compare's Versions mode (docs/COMPARE.md) on a repository built here in
## the fixtures folder: `topic` (tagged `old` before) rebased onto a `main`
## that moved, with "Add e" kept, "Add g" dropped, "Edit long" edited (its
## line and its message) and "Add x" added. Switches Changes | Versions,
## checks the pairs' header, chips and dimming, the edited commit's Message
## row and interdiff, a kept commit's own files, that a side pick keeps the
## mode, that the working copy turns it off, and switches back. Skipped
## without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const LONG: String = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n"


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("compare_versions_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("compare-versions")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready() and session.default_base() == "main"),
			"the repository opens with main as its default branch")
	var worktree: WorktreeView = page.active_view()
	var compare: CompareView = worktree.compare()

	# Changes first: the switch offers Versions.
	worktree.open_compare("old", "topic", false)
	expect(await _compared(session), "old ⇄ topic compares")
	var switch: SegmentedControl = compare.mode_switch()
	expect_eq(switch.value(), "changes", "the switch starts on Changes")
	expect(Actions.is_enabled(&"compare.versions"), "Versions is offered")
	expect_eq(switch.choice_button("changes").theme_type_variation, &"QuietSegmentedButtonFirst",
			"the bar's switch is the quiet one")
	expect(switch.get_global_rect().position.x > compare.bar_button("right").get_global_rect().end.x + 100.0,
			"the switch sits at the right, apart from the sides")

	# Versions: the pairs, newest first.
	switch.choice_button("versions").pressed.emit()
	expect(await wait_until(func() -> bool: return String(session.compare_info().get("mode", "")) == "versions"),
			"the switch asks for Versions")
	expect(await _compared(session), "the versions load")
	expect_eq(switch.value(), "versions", "the switch shows Versions")
	expect(compare.shows_versions(), "the view shows the versions")
	expect(not compare.bar_button("merge").visible, "no Merge… in Versions")
	expect(not Actions.is_enabled(&"compare.full_difference"), "no Include pill in Versions")
	var info: Dictionary = session.compare_info()
	expect_eq(info.get("pairs", {}), {"same": 1, "edited": 1, "dropped": 1, "added": 1}, "one pair of each kind")
	var commits: CompareCommitList = compare.commit_list()
	expect_eq(commits.kind_at(0), "all", "All changes first")
	expect_eq(commits.kind_at(1), "versions", "then the pairs' header")
	expect_eq(commits.versions_text(), "1 kept · 1 edited · 1 dropped · 1 added", "the header counts the pairs")
	var rows: Dictionary = {}
	for row: int in commits.row_count():
		if commits.kind_at(row) == "commit":
			rows[String(commits.commit_at(row)["subject"])] = row
	expect_eq(rows.size(), 4, "four commits listed: %s" % ", ".join(rows.keys()))
	expect_eq(int(rows.get("Add x", -1)), 2, "the new version's newest commit first")
	expect_eq(String(commits.commit_at(rows["Add g"])["pair"]), "dropped", "Add g was dropped")
	expect(commits.is_row_dimmed(rows["Add g"]), "a dropped commit is dimmed")
	expect(not commits.is_row_dimmed(rows["Add e"]), "a kept one is not")
	expect(compare.bar_button("left").tooltip_text.begins_with(tr("Old version")), "the left chip is the old version")
	expect(compare.bar_button("right").tooltip_text.begins_with(tr("New version")), "the right chip is the new one")

	# The edited commit: its message, then how its patch changed.
	commits.select_only(rows["Edit long"])
	expect(await wait_until(func() -> bool: return _focus_loaded(session, true)), "the edited commit's interdiff loads")
	var files: CompareFileList = compare.file_list()
	expect(await wait_until(func() -> bool: return files.row_count() == 2), "the message and long.txt changed")
	expect(bool(files.row(0).get("message", false)), "the message comes first")
	expect_eq(String(files.row(0).get("label", "")), tr("Message"), "named Message")
	expect_eq(String(files.row(1).get("path", "")), "long.txt", "then long.txt")
	expect(not compare.can_restore("left") and not compare.can_restore("right"), "a patch is not restored")
	files.select_only(1)
	expect(await wait_until(func() -> bool:
		var diff: Dictionary = session.compare_diff_info()
		return String(diff.get("state", "")) == "ready" and String(diff.get("path", "")) == "long.txt"),
			"long.txt's interdiff loads")
	expect(bool(session.compare_diff_info().get("interdiff", false)), "it is an interdiff")
	expect(await wait_until(func() -> bool: return compare.diff_panel().view().row_count() > 0), "the interdiff shows")
	files.select_only(0)
	expect(await wait_until(func() -> bool:
		var diff: Dictionary = session.compare_diff_info()
		return bool(diff.get("message", false)) and String(diff.get("state", "")) == "ready"),
			"the message's interdiff loads")
	expect_eq(compare.diff_panel().path_text(), tr("Message"), "the diff header says Message")

	# A kept commit shows its own files.
	commits.select_only(rows["Add e"])
	expect(await wait_until(func() -> bool: return _focus_loaded(session, false)), "the kept commit loads")
	expect(await wait_until(func() -> bool: return files.row_count() == 1 and String(files.row(0).get("path", "")) == "e.txt"),
			"its own file")

	# Swap keeps the mode; the working copy is not a version.
	expect(Actions.run_action(&"compare.swap"), "Swap runs")
	expect(await _compared(session), "the swapped versions load")
	expect(compare.shows_versions(), "Swap keeps Versions")
	worktree.open_compare("main", "", true)
	expect(await _compared(session), "main ⇄ working copy compares")
	expect_eq(switch.value(), "changes", "the working copy shows Changes")
	expect(switch.choice_button("versions").disabled, "Versions is greyed")
	expect_eq(Actions.disabled_reason(&"compare.versions"), "The working copy is not a version", "it says why")

	# And back to Changes from Versions.
	worktree.open_compare("old", "topic", false, "versions")
	expect(await _compared(session), "the versions load again")
	expect(Actions.run_action(&"compare.versions"), "the action switches back")
	expect(await wait_until(func() -> bool: return String(session.compare_info().get("mode", "")) != "versions"),
			"Changes again")
	expect(await _compared(session), "the changes load")
	expect_eq(switch.value(), "changes", "the switch shows Changes")
	main.queue_free()
	await get_tree().process_frame


func _compared(session: RepoSession) -> bool:
	await get_tree().process_frame
	return await wait_until(func() -> bool:
		var info: Dictionary = session.compare_info()
		return String(info.get("state", "")) == "ready" and not bool(info.get("reloading", false)))


## Whether the focused commit's files loaded, an interdiff or not.
func _focus_loaded(session: RepoSession, interdiff: bool) -> bool:
	var info: Dictionary = session.compare_info()
	return bool(info.get("interdiff", false)) == interdiff and String(info.get("focus_state", "")) == "ready"


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_commit(repo, "long.txt", LONG, "Base")
	_git(repo, ["checkout", "-q", "-b", "topic"])
	var e: String = _commit(repo, "e.txt", "e\n", "Add e")
	_commit(repo, "g.txt", "g\n", "Add g")
	_commit(repo, "long.txt", LONG.replace("5\n", "five\n"), "Edit long")
	_git(repo, ["tag", "old"])
	_git(repo, ["checkout", "-q", "main"])
	_commit(repo, "main.txt", "main\n", "Main moves on")
	_git(repo, ["checkout", "-q", "-B", "topic", "main"])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "cherry-pick", e])
	_commit(repo, "long.txt", LONG.replace("5\n", "FIVE\n"), "Edit long\n\nLouder now")
	_commit(repo, "x.txt", "x\n", "Add x")


## Writes `file` and commits it; returns the commit.
func _commit(repo: String, file: String, text: String, message: String) -> String:
	write_file(repo.path_join(file), text)
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", message])
	return _git(repo, ["rev-parse", "HEAD"])


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
