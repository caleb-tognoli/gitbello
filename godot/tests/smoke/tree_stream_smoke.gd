extends SmokeTest
## All files with the file list shown as a tree (docs/HISTORY.md, All
## files): History's and Compare's cards in the tree's order (folders
## first), a mode flip ordering them again, a folder row putting its first
## file's card at the top, and a card under a closed folder selecting that
## folder. Builds its own repository: `topic` changes a.txt, b/x.txt, c.txt
## and c/y.txt over `main`. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FLAT: PackedStringArray = ["a.txt", "b/x.txt", "c.txt", "c/y.txt"]
const TREE: PackedStringArray = ["b/x.txt", "c/y.txt", "a.txt", "c.txt"]


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("tree_stream_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("tree-stream")
	_build_repo(repo)
	var head: String = _git(repo, ["rev-parse", "HEAD"])

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository loads")

	# History.
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	var files: CommitFileList = details.file_list()
	Core.set_history_all_files(true)
	get_tree().call_group(CommitDetails.GROUP, &"set_all_files", true)
	details.show_commit(head)
	var stream: DiffStream = details.stream()
	expect(await wait_until(func() -> bool: return stream.entry_count() == 4), "a card per file")
	expect_eq(_paths(stream), FLAT, "the list's order")
	expect(Actions.run_action(&"history.files_tree"), "Show commit files as a tree runs")
	expect(await wait_until(func() -> bool: return _paths(stream) == TREE), "the tree's order: %s" % [_paths(stream)])
	expect(await wait_until(func() -> bool: return files.row_count() == 6), "the list is a tree")

	# A folder row: its first file's card at the top.
	var c: int = _folder(files, "c")
	files.select_only(c)
	var y_entry: int = stream.entry_of_file(stream.file_of_path("c/y.txt"))
	expect(await wait_until(func() -> bool: return stream.top_entry() == y_entry),
			"c/ puts c/y.txt's card at the top: %d" % stream.top_entry())

	# A card under a closed folder selects the folder.
	files.set_group_open(_folder(files, "b"), false)
	files.select_only(files.row_count() - 1)
	var x_entry: int = stream.entry_of_file(stream.file_of_path("b/x.txt"))
	expect_eq(_paths(stream), TREE, "a closed folder keeps its card")
	stream.set_scroll_offset(stream.entry_top(x_entry) + 4.0)
	expect(await wait_until(func() -> bool: return files.cursor == _folder(files, "b")),
			"scrolling to b/x.txt's card selects b/: %d" % files.cursor)

	expect(Actions.run_action(&"history.files_tree"), "back to a list")
	expect(await wait_until(func() -> bool: return _paths(stream) == FLAT), "the list's order again")

	# Compare.
	var worktree: WorktreeView = page.active_view()
	var compare: CompareView = worktree.compare()
	Core.set_compare_all_files(true)
	get_tree().call_group(CompareView.GROUP, &"set_all_files", true)
	Core.set_list_tree("compare", true)
	worktree.open_compare("main", "topic", false)
	var compare_stream: DiffStream = compare.stream()
	expect(await wait_until(func() -> bool: return _paths(compare_stream) == TREE),
			"Compare's cards in the tree's order: %s" % [_paths(compare_stream)])
	compare.filter_field().set_text("c")
	expect(await wait_until(func() -> bool: return _paths(compare_stream) == PackedStringArray(["c/y.txt", "c.txt"])),
			"filtered, each card its own file: %s" % [_paths(compare_stream)])
	compare.filter_field().set_text("")

	Core.set_list_tree("compare", false)
	Core.set_compare_all_files(false)
	Core.set_history_all_files(false)
	main.queue_free()


## The stream's cards as paths, in order.
static func _paths(stream: DiffStream) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for index: int in stream.entry_count():
		var data: Dictionary = stream.entry(index)
		if String(data.get("kind", "")) == "file":
			out.append(String(data["path"]))
	return out


## The row of folder `path`, or -1.
static func _folder(list: FoldingFileList, path: String) -> int:
	for index: int in list.row_count():
		var data: Dictionary = list.row(index)
		if FoldingFileList.is_folder(data) and String(data["path"]) == path:
			return index
	return -1


func _build_repo(repo: String) -> void:
	for dir: String in ["b", "c"]:
		DirAccess.make_dir_recursive_absolute(repo.path_join(dir))
	_git(repo, ["init", "-q", "-b", "main"])
	for path: String in FLAT:
		write_file(repo.path_join(path), _lines("base"))
	_commit(repo, "base")
	_git(repo, ["checkout", "-q", "-b", "topic"])
	for path: String in FLAT:
		write_file(repo.path_join(path), _lines("topic"))
	_commit(repo, "topic")


## 80 lines, so each card is taller than a step of the scroll.
static func _lines(word: String) -> String:
	var out: String = ""
	for line: int in 80:
		out += "%s %d\n" % [word, line]
	return out


func _commit(repo: String, message: String) -> void:
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", message])


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
