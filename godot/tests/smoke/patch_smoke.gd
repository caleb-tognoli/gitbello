extends SmokeTest
## Save as patch: a History commit (named as `git format-patch` names it,
## the folder remembered, the toast with Show in folder), refused on a merge
## commit and with two commits selected; then Compare's All changes against
## the working copy (the untracked file included), one file, and in
## `main~2` ⇄ `main` the merge refused and a commit saved.
## The native save dialog is replaced by `RepoOps.patch_picker`, which saves
## next to the fixtures. On fixture `history` (see `gitbello-cli fixture
## --history`): Improve login, Merge side, …; the working tree edits
## `src/login/auth.rs` and has an untracked `notes.txt`. Read-only on the
## repository. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")

## What the picker was asked: `[file name, folder]` per save.
var _asked: Array[PackedStringArray] = []
var _out_dir: String = ""


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("patch_smoke: no --fixtures, skipped")
		return
	_out_dir = fixtures.path_join("patches")
	DirAccess.make_dir_recursive_absolute(_out_dir)
	RepoOps.patch_picker = func(file_name: String, folder: String, picked: Callable) -> void:
		_asked.append(PackedStringArray([file_name, folder]))
		picked.call(_out_dir.path_join(file_name))
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var repo: String = fixtures.path_join("history")
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository opens")
	var worktree: WorktreeView = page.active_view()
	var toasts: Toasts = main.toasts()

	# History: one commit saves as a mail.
	worktree.show_view(WorktreeView.View.HISTORY)
	var list: CommitList = page.history().commit_list()
	expect(await wait_until(func() -> bool: return _row_of(list, "Merge side") >= 0), "History lists the merge")
	list.select_only(_row_of(list, "Improve login"))
	expect(Actions.is_enabled(&"commit.save_patch"), "a commit can be saved: %s" % Actions.disabled_reason(&"commit.save_patch"))
	expect(Actions.run_action(&"commit.save_patch"), "Save commit as patch runs")
	expect_eq(_asked.size(), 1, "it asks where")
	expect_eq(_asked[0][0], "0001-Improve-login.patch", "named as git format-patch names it")
	expect_eq(_asked[0][1].replace("\\", "/"), repo.get_base_dir().replace("\\", "/"), "first beside the repository")
	var commit_patch: String = _out_dir.path_join("0001-Improve-login.patch")
	expect(await wait_until(func() -> bool: return FileAccess.file_exists(commit_patch)), "the patch is written")
	var text: String = FileAccess.get_file_as_string(commit_patch)
	expect(text.begins_with("From ") and text.contains("Subject: [PATCH] Improve login"), "a format-patch mail: %s" % text.left(200))
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has(tr("Saved patch"))),
			"the toast says so: %s" % [toasts.toast_texts()])
	expect(toasts.fix_labels().has(tr("Show in folder")), "and offers Show in folder: %s" % [toasts.fix_labels()])
	expect_eq(Core.last_patch_folder().replace("\\", "/"), _out_dir.replace("\\", "/"), "the folder is remembered")

	# A merge commit, and two commits, are refused.
	list.select_only(_row_of(list, "Merge side"))
	expect(not Actions.is_enabled(&"commit.save_patch"), "a merge cannot be saved")
	expect_eq(Actions.disabled_reason(&"commit.save_patch"), tr("Merge commits can't be saved as a patch"), "it says why")
	list.select_only(_row_of(list, "Improve login"))
	list._toggle(_row_of(list, "Check tokens"))
	expect_eq(page.history().selected_pair().size(), 2, "two commits are selected")
	expect_eq(Actions.disabled_reason(&"commit.save_patch"), tr("Compare the commits to save a patch"),
			"two commits point to Compare")

	# Compare against the working copy: All changes, with the untracked file.
	worktree.open_compare("main", "", true)
	var compare: CompareView = worktree.compare()
	expect(await wait_until(func() -> bool:
		return String(session.compare_info().get("state", "")) == "ready" and compare.file_list().row_count() >= 2),
			"main ⇄ working copy compares")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"compare.save_patch")),
			"All changes can be saved: %s" % Actions.disabled_reason(&"compare.save_patch"))
	expect(Actions.run_action(&"compare.save_patch"), "Save as patch runs on All changes")
	expect_eq(_asked[-1][0], "main-vs-Working-copy.patch", "named after the sides")
	expect_eq(_asked[-1][1].replace("\\", "/"), _out_dir.replace("\\", "/"), "starting in the last folder")
	var all_patch: String = _out_dir.path_join("main-vs-Working-copy.patch")
	expect(await wait_until(func() -> bool: return FileAccess.file_exists(all_patch)), "the comparison is written")
	text = FileAccess.get_file_as_string(all_patch)
	expect(text.contains("b/notes.txt") and text.contains("new file mode"), "the untracked file is a new file")
	expect(text.contains("src/login/auth.rs"), "with the edit")
	expect(session.change_index("notes.txt") >= 0 and _code(session, "notes.txt") == "?", "notes.txt stays untracked")

	# One file, from its menu's action.
	compare.file_list().select_only(session.compare_file_index("notes.txt"))
	expect(await wait_until(func() -> bool: return compare.current_file() == "notes.txt"), "notes.txt is selected")
	expect(Actions.run_action(&"compare.save_file_patch"), "Save file as patch runs")
	expect_eq(_asked[-1][0], "notes.txt.patch", "named after the file")
	var file_patch: String = _out_dir.path_join("notes.txt.patch")
	expect(await wait_until(func() -> bool: return FileAccess.file_exists(file_patch)), "the file's patch is written")
	text = FileAccess.get_file_as_string(file_patch)
	expect(text.contains("notes.txt") and not text.contains("auth.rs"), "only that file: %s" % text.left(200))

	# A commit of the comparison: the merge is refused, a commit saves.
	worktree.open_compare("main~2", "main", false)
	expect(await wait_until(func() -> bool:
		return String(session.compare_info().get("state", "")) == "ready" and compare.commit_list().row_count() > 2),
			"main~2 ⇄ main compares")
	var commits: CompareCommitList = compare.commit_list()
	var merge_row: int = _compare_row(commits, "Merge side")
	expect(merge_row >= 0, "the merge is listed")
	commits.select_only(merge_row)
	expect_eq(Actions.disabled_reason(&"compare.save_patch"), tr("Merge commits can't be saved as a patch"),
			"a merge cannot be saved from Compare either")
	commits.select_only(_compare_row(commits, "Improve login"))
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"compare.save_patch")), "a commit can be saved")
	expect(Actions.run_action(&"compare.save_patch"), "Save as patch runs on the commit")
	expect_eq(_asked[-1][0], "0001-Improve-login.patch", "named after the commit")
	RepoOps.patch_picker = Callable()
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


## The row of the History commit with `subject`, or -1.
static func _row_of(list: CommitList, subject: String) -> int:
	for row: int in list.row_count():
		if String(list.row_data(row).get("subject", "")) == subject:
			return row
	return -1


## The row of the Compare commit with `subject`, or -1.
static func _compare_row(list: CompareCommitList, subject: String) -> int:
	for row: int in list.row_count():
		if list.kind_at(row) == "commit" and String(list.commit_at(row).get("subject", "")) == subject:
			return row
	return -1


## The change code of `path` in the Changes list (`M`, `?`, ...), or "".
func _code(session: RepoSession, path: String) -> String:
	var index: int = session.change_index(path)
	if index < 0:
		return ""
	var rows: Array[Dictionary] = session.change_rows(index, 1)
	return String(rows[0].get("code", "")) if not rows.is_empty() else ""
