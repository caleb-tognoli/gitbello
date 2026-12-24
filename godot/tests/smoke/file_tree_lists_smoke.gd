extends SmokeTest
## A commit's files, Compare's files and a shelf's files as folder trees
## (docs/UX.md, "File lists as a tree"): each list's rows, the folder empty
## state, Left closing a folder, a folder's menu with its list's extras
## (Compare's Save as patch… and Restore, the shelf's Restore files and
## Discard files), the discard form on a shelved folder and Restore files
## bringing a folder's files back. Builds its own repository: `topic`
## changes src/core/a.rs, src/ui/b.gd and top.txt and adds src/ui/c.gd over
## `main`; a shelf on topic holds docs/readme.md, src/core/a.rs, src/ui/b.gd
## and top.txt.
## Skipped without `--fixtures`.

const ChangesSmoke: GDScript = preload("res://tests/smoke/file_tree_changes_smoke.gd")
const MAIN: PackedScene = preload("res://app/main/main.tscn")
const COMMIT_ROWS: Array[String] = [
	"src/ (3)", "  core/ (1)", "    a.rs", "  ui/ (2)", "    b.gd", "    c.gd", "top.txt",
]


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("file_tree_lists_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("file-tree-lists")
	_build_repo(repo)
	var head: String = _git(repo, ["rev-parse", "HEAD"])

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready() and session.shelves().size() == 1),
			"the repository and its shelf load")

	# A commit's files.
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	var commit_files: CommitFileList = details.file_list()
	details.show_commit(head)
	expect(await wait_until(func() -> bool: return commit_files.row_count() == 4), "the commit's four files list")
	expect(Core.set_list_tree("commit", true), "the commit's tree saves")
	expect(await wait_until(func() -> bool: return commit_files.row_count() == 7),
			"the commit's tree: %s" % [ChangesSmoke.describe(commit_files)])
	expect_eq(ChangesSmoke.describe(commit_files), COMMIT_ROWS, "folders first, names only")
	commit_files.grab_focus()
	# A file's diff still loading when its folder is picked stays off it.
	commit_files.select_only(4)
	commit_files.select_only(3)
	expect(await wait_until(func() -> bool: return details.diff_panel().files_text().begins_with("src/ui 2")),
			"a folder shows its files: %s" % details.diff_panel().files_text())
	var folder: String = details.diff_panel().files_text()
	expect(await wait_until(func() -> bool: return String(session.commit_diff_info().get("state", "")) != "loading"),
			"the file's diff is dropped or done")
	await get_tree().process_frame
	expect_eq(details.diff_panel().files_text(), folder, "the file's diff stays off the folder")
	# The commit showing again keeps the folder: History selecting it once its
	# rows land or clicked again, and a refresh's placeholder before it.
	details.show_commit(head)
	expect_eq(commit_files.cursor, 3, "the same commit again keeps ui: %s" % [commit_files.row(commit_files.cursor)])
	expect_eq(details.diff_panel().files_text(), folder, "with its files")
	details.show_placeholder()
	details.show_commit(head)
	expect_eq(commit_files.cursor, 3, "a refresh keeps ui: %s" % [commit_files.row(commit_files.cursor)])
	expect_eq(details.diff_panel().files_text(), folder, "with its files again")
	commit_files.grab_focus()
	expect(commit_files.has_focus(), "the commit's files take the focus: %s" % get_viewport().gui_get_focus_owner())
	expect_eq(commit_files.cursor, 3, "ui is still selected: %s" % [commit_files.row(commit_files.cursor)])
	press("Left")
	expect_eq(commit_files.row_count(), 5, "Left closes ui")
	expect_eq(commit_files.shown_row_of("src/ui/c.gd"), 3, "ui stands for c.gd")
	press("Left")
	expect_eq(commit_files.cursor, 0, "Left on a closed folder goes up to src")
	expect(commit_files.has_focus(), "and stays in the files")
	commit_files.select_only(0)
	commit_files.context_menu_requested.emit(0, Vector2(4.0, 4.0))
	var menu: ActionMenu = details.file_menu()
	expect_eq(menu.get_item_text(0), "3 files", "the folder's menu is titled with its count")
	var labels: PackedStringArray = menu.labels()
	for label: String in ["Copy path", "Fold folder…"]:
		expect(labels.has(label), "the commit folder's menu has %s: %s" % [label, labels])
	var history_of: ActionMenu = menu.submenu("History of")
	expect(history_of != null and history_of.labels() == PackedStringArray(["src/"]), "History of ▸ the folder")
	expect(not labels.has("Expand all folders"), "what acts on the whole list is in the header's menu: %s" % labels)
	menu.hide()
	expect(Actions.run_action(&"tree.expand_folders"), "Expand all folders runs")
	expect_eq(commit_files.row_count(), 7, "every folder opens")
	expect(Core.set_list_tree("commit", false), "back to a list")
	expect(await wait_until(func() -> bool: return commit_files.row_count() == 4), "four files again")
	# A picked file stays picked too, with its diff.
	var top: int = commit_files.shown_row_of("top.txt")
	commit_files.select_only(top)
	expect(await wait_until(func() -> bool: return details.diff_panel().shown_path() == "top.txt"), "top.txt's diff shows")
	details.show_placeholder()
	details.show_commit(head)
	expect_eq(commit_files.path_at(commit_files.cursor), "top.txt", "a refresh keeps top.txt")
	expect(await wait_until(func() -> bool: return details.diff_panel().shown_path() == "top.txt"),
			"with its diff: %s" % details.diff_panel().shown_path())
	details.show_commit(head)
	expect_eq(commit_files.path_at(commit_files.cursor), "top.txt", "the same commit again keeps top.txt")

	# Compare's files.
	var worktree: WorktreeView = page.active_view()
	var compare: CompareView = worktree.compare()
	var compare_files: CompareFileList = compare.file_list()
	worktree.open_compare("main", "topic", false)
	expect(await wait_until(func() -> bool: return compare_files.row_count() == 4), "main ⇄ topic lists four files")
	expect(Core.set_list_tree("compare", true), "Compare's tree saves")
	expect(await wait_until(func() -> bool: return compare_files.row_count() == 7),
			"Compare's tree: %s" % [ChangesSmoke.describe(compare_files)])
	expect_eq(ChangesSmoke.describe(compare_files), COMMIT_ROWS, "the same tree")
	compare_files.select_only(3)
	expect(await wait_until(func() -> bool: return compare.diff_panel().files_text().begins_with("src/ui 2")),
			"a folder shows its files: %s" % compare.diff_panel().files_text())
	expect_eq(compare.current_files(), PackedStringArray(["src/ui/b.gd", "src/ui/c.gd"]), "the folder's files are current")
	expect(Actions.is_enabled(&"compare.save_file_patch"), "Save as patch… takes the folder")
	compare_files.context_menu_requested.emit(3, Vector2(4.0, 4.0))
	var compare_menu: ActionMenu = compare.file_menu()
	expect_eq(compare_menu.get_item_text(0), "2 files", "titled with its count")
	labels = compare_menu.labels()
	for label: String in ["Save as patch…", "Restore from main", "Restore from topic", "Fold folder…"]:
		expect(labels.has(label), "Compare's folder menu has %s: %s" % [label, labels])
	compare_menu.hide()
	expect(Core.set_list_tree("compare", false), "back to a list")

	# A shelf's files.
	expect(Actions.run_action(&"view.shelves"), "Shelves opens")
	var view: ChangesView = page.changes()
	var shelf_files: ShelfFileList = view.shelf_files()
	view.shelf_band().select_shelf(String(session.shelves()[0]["oid"]))
	expect(await wait_until(func() -> bool: return shelf_files.row_count() == 4), "the shelf's four files list")
	expect(Core.set_list_tree("shelf", true), "the shelf's tree saves")
	expect(await wait_until(func() -> bool: return shelf_files.row_count() == 8),
			"the shelf's tree: %s" % [ChangesSmoke.describe(shelf_files)])
	expect_eq(ChangesSmoke.describe(shelf_files),
			["docs/ (1)", "  readme.md", "src/ (2)", "  core/ (1)", "    a.rs", "  ui/ (1)", "    b.gd", "top.txt"],
			"the shelf's tree rows")
	shelf_files.select_only(0)
	expect(await wait_until(func() -> bool: return view.diff_panel().files_text().begins_with("docs 1 +")),
			"a shelved folder shows its files, their lines counted: %s" % view.diff_panel().files_text())
	shelf_files.context_menu_requested.emit(0, Vector2(4.0, 4.0))
	var shelf_menu: ActionMenu = view.context_menu()
	expect_eq(shelf_menu.get_item_text(0), "1 file", "titled with its count")
	labels = shelf_menu.labels()
	for label: String in ["Restore", "Discard", "Copy path"]:
		expect(labels.has(label), "the shelf folder's menu has %s: %s" % [label, labels])
	expect(not labels.has("Fold folder…"), "and no Fold folder…")
	var form: FormDialog = page.ops().form()
	expect(shelf_menu.press("Discard"), "Discard runs on the folder")
	expect(await wait_until(func() -> bool: return form.visible), "the form opens")
	expect(form.item_texts().has("docs/readme.md"), "it lists the folder's file: %s" % form.item_texts())
	form.hide()

	shelf_files.select_only(2)
	shelf_files.context_menu_requested.emit(2, Vector2(4.0, 4.0))
	expect(view.context_menu().labels().has("Discard files"), "a folder of two: Discard files")
	expect(view.context_menu().press("Restore files"), "Restore files runs on src")
	expect(await wait_until(func() -> bool:
		return session.change_index("src/ui/b.gd") >= 0 and session.change_index("src/core/a.rs") >= 0),
			"the folder's files are back in Changes")
	expect_eq(session.change_index("top.txt"), -1, "the rest stays shelved")
	expect(Core.set_list_tree("shelf", false), "back to a list")
	main.queue_free()


func _build_repo(repo: String) -> void:
	for dir: String in ["docs", "src/core", "src/ui"]:
		DirAccess.make_dir_recursive_absolute(repo.path_join(dir))
	_git(repo, ["init", "-q", "-b", "main"])
	for path: String in ["docs/readme.md", "src/core/a.rs", "src/ui/b.gd", "top.txt"]:
		write_file(repo.path_join(path), "base\n")
	_commit(repo, "base")
	_git(repo, ["checkout", "-q", "-b", "topic"])
	for path: String in ["src/core/a.rs", "src/ui/b.gd", "top.txt"]:
		write_file(repo.path_join(path), "topic\n")
	write_file(repo.path_join("src/ui/c.gd"), "new\n")
	_commit(repo, "topic")
	for path: String in ["docs/readme.md", "src/core/a.rs", "src/ui/b.gd", "top.txt"]:
		write_file(repo.path_join(path), "shelved\n")
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "stash", "push", "-q", "-m", "work"])


func _commit(repo: String, message: String) -> void:
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", message])


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
