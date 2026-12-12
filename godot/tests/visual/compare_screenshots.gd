extends Node
## Captures Compare in numbered shots, dark then light: All
## changes and its menu, a commit with its details, the commit and file
## menus, Save as patch's toast (saved to a temp folder), the
## working-copy side, both sides moved (the Include pill off with the left
## side's commits dimmed, hovered, then on from a selected commit, each
## with a 3x crop of the pill's row), a folded section, History's details with two commits selected, those commits
## compared and the Recent popover listing them by subject; then All files
## mode, dark then light: the files header's menu (drawn in),
## `shots/before` ⇄ `shots/all-files` (branches it makes with plumbing, the
## working copy untouched: four files changed) as cards, Find across them and a card
## lower down under its sticky header. Pass
## --repo=<CLI fixture repo> --out=<directory> and launch windowed with
## GITBELLO_CONFIG set to a scratch file (recent comparisons are saved
## there). It fetches the fixture's origin: throwaway fixtures only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 1


func _ready() -> void:
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty():
		printerr("compare_screenshots: pass --repo=<fixture> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	get_window().size = Vector2i(1400, 860)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready()):
		return
	var worktree: WorktreeView = page.active_view()
	var compare: CompareView = worktree.compare()
	# Both sides moved once origin/main has the fixture's remote commit.
	Actions.run_action(&"sync.fetch")
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		# All changes: feature/login ⇄ main, app.txt's diff.
		worktree.open_compare("feature/login", "main", false)
		if not await _compared(session) or not await _wait(func() -> bool:
			return compare.diff_panel().view().row_count() > 0):
			return
		var commits: CompareCommitList = compare.commit_list()
		await _shot("all-changes-" + mode, null)
		commits.context_menu_requested.emit(0, Vector2(160, commits.row_extent(0) * 0.5))
		await _shot("all-changes-menu-" + mode, compare.commit_menu())
		compare.commit_menu().hide()
		# main's commit: its details over its files.
		commits.select_only(2)
		if not await _wait(func() -> bool:
			return compare.details_header().visible and compare.diff_panel().view().row_count() > 0):
			return
		await _shot("commit-" + mode, null)
		commits.context_menu_requested.emit(2, Vector2(160, commits.row_top(2) + commits.row_extent(2) * 0.5))
		await _shot("commit-menu-" + mode, compare.commit_menu())
		compare.commit_menu().hide()
		var files: VirtualList = compare.file_list()
		files.context_menu_requested.emit(0, Vector2(120, files.row_height() * 0.5))
		await _shot("file-menu-" + mode, compare.file_menu())
		compare.file_menu().hide()
		# Save as patch (the save dialog replaced): the toast.
		var patches: String = OS.get_temp_dir().path_join("gitbello-compare-shots")
		DirAccess.make_dir_recursive_absolute(patches)
		RepoOps.patch_picker = func(file_name: String, _folder: String, picked: Callable) -> void:
			picked.call(patches.path_join(file_name))
		Actions.run_action(&"compare.save_file_patch")
		if not await _wait(func() -> bool: return main.toasts().toast_texts().has(tr("Saved patch"))):
			return
		await _shot("saved-patch-" + mode, null)
		RepoOps.patch_picker = Callable()
		# main ⇄ the working copy.
		worktree.open_compare("main", "", true)
		if not await _compared(session):
			return
		await _shot("working-copy-" + mode, null)
		# main ⇄ origin/main: each has a commit the other lacks.
		worktree.open_compare("main", "origin/main", false)
		if not await _wait(func() -> bool:
			var info: Dictionary = session.compare_info()
			return String(info.get("state", "")) == "ready" and not bool(info.get("reloading", false)) \
					and int(info.get("only_left", 0)) > 0 and int(info.get("only_right", 0)) > 0):
			return
		await _shot("both-moved-" + mode, null)
		await _crop("include-off-" + mode, commits)
		commits._set_pill_hovered(true)
		await _crop("include-hover-" + mode, commits)
		commits._set_pill_hovered(false)
		# From a selected commit, the pill selects All changes.
		commits.select_only(2)
		if not await _wait(func() -> bool: return not compare.focused_commit().is_empty()):
			return
		commits.include_toggled.emit()
		if not await _compared(session):
			return
		await _shot("included-" + mode, null)
		await _crop("include-on-" + mode, commits)
		commits.toggle_section("left")
		await _shot("folded-" + mode, null)
		commits.toggle_section("left")
		commits.include_toggled.emit()
		if not await _compared(session):
			return
		# History: two commits selected offer Compare commits.
		Actions.run_action(&"compare.close")
		worktree.show_view(WorktreeView.View.HISTORY)
		var list: CommitList = page.history().commit_list()
		if not await _wait(func() -> bool: return list.row_count() >= 2):
			return
		list.select_only(1)
		list._toggle(2)
		await _shot("history-pair-" + mode, null)
		Actions.run_action(&"history.compare_selected")
		if not await _compared(session):
			return
		await _shot("commit-sides-" + mode, null)
		# Back to main ⇄ origin/main: Recent lists the commits by subject.
		worktree.open_compare("main", "origin/main", false)
		if not await _compared(session):
			return
		compare.show_recent()
		await _shot("recent-" + mode, compare.recent_popover())
		compare.recent_popover().hide()
		Actions.run_action(&"compare.close")
		list.select_only(0)
	await _all_files(worktree, compare, session, repo, main.toasts())
	Actions.run_action(&"view.theme_dark")
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## All files mode on shots/before ⇄ shots/all-files, dark then light; off
## again.
func _all_files(worktree: WorktreeView, compare: CompareView, session: RepoSession, repo: String,
		toasts: Toasts) -> void:
	_make_branch(repo)
	toasts.close_all()
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		worktree.open_compare("shots/before", "shots/all-files", false)
		if not await _compared(session):
			return
		Actions.run_action(&"compare.all_files")
		var stream: DiffStream = compare.stream()
		if not await _wait(func() -> bool: return stream.entry_count() == 4 and _card_ready(stream, 0) and _card_ready(stream, 1)):
			return
		var header: ListHeader = compare.list_header()
		header.context_menu_requested.emit(header.get_screen_position() + header.size * 0.5)
		print("  files header menu: %s" % [compare.files_header_menu().labels()])
		await _shot("all-files-menu-" + mode, compare.files_header_menu(), header.get_global_rect().get_center())
		compare.files_header_menu().hide()
		await _shot("all-files-" + mode, null)
		var first: DiffPanel = stream.panel_of_entry(0)
		first.view().grab_focus()
		var bar: StreamFind = stream.find_bar()
		bar.open()
		bar.field().set_text("token")
		if not await _wait(func() -> bool: return bar.count_text().begins_with("1/") and not bar.count_text().ends_with("+")):
			return
		print("  find: %s" % bar.count_text())
		await _shot("all-files-find-" + mode, null)
		bar.close()
		compare.file_list().select_only(session.compare_file_index("src/parser.gd"))
		if not await _wait(func() -> bool: return _card_ready(stream, stream.entry_of_file(stream.file_of_path("src/parser.gd")))):
			return
		stream.set_scroll_offset(stream.scroll_offset() + 260.0)
		await _shot("all-files-sticky-" + mode, null)
		Actions.run_action(&"compare.all_files")
		Actions.run_action(&"compare.close")


static func _card_ready(stream: DiffStream, index: int) -> bool:
	return String(stream.entry(index).get("state", "")) == "ready"


## Branches `shots/before` (main with two scripts) and `shots/all-files`
## (on it: two scripts edited, one added, the README edited), written with
## a scratch index so the working copy and the real index stay as they are.
func _make_branch(repo: String) -> void:
	var scratch: String = OS.get_temp_dir().path_join("gitbello-compare-shots")
	DirAccess.make_dir_recursive_absolute(scratch)
	OS.set_environment("GIT_INDEX_FILE", scratch.path_join("index"))
	for key: String in ["AUTHOR", "COMMITTER"]:
		OS.set_environment("GIT_%s_NAME" % key, "Ada")
		OS.set_environment("GIT_%s_EMAIL" % key, "ada@example.com")
	_git(repo, ["read-tree", "main"])
	var before: Dictionary[String, String] = {
		"src/parser.gd": _script("Parser", 70, []),
		"src/lexer.gd": _script("Lexer", 40, []),
	}
	var base: String = _commit_files(repo, scratch, before, "main", "Add the parser")
	var after: Dictionary[String, String] = {
		"src/parser.gd": _script("Parser", 70, [12, 48]),
		"src/lexer.gd": _script("Lexer", 40, [20]),
		"src/tokens.gd": _script("Tokens", 18, []),
		"README.md": "# App\n\nParses token streams.\n",
	}
	var tip: String = _commit_files(repo, scratch, after, base, "Tokenize in one pass")
	_git(repo, ["branch", "-f", "shots/before", base])
	_git(repo, ["branch", "-f", "shots/all-files", tip])
	for key: String in ["GIT_INDEX_FILE", "GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_NAME",
			"GIT_COMMITTER_EMAIL"]:
		OS.unset_environment(key)


## Writes `files` into the scratch index and commits its tree on `parent`.
func _commit_files(repo: String, scratch: String, files: Dictionary[String, String], parent: String,
		message: String) -> String:
	for path: String in files:
		var file: String = scratch.path_join(path.get_file())
		var out: FileAccess = FileAccess.open(file, FileAccess.WRITE)
		out.store_string(files[path])
		out.close()
		var blob: String = _git(repo, ["hash-object", "-w", "--no-filters", file])
		_git(repo, ["update-index", "--add", "--cacheinfo", "100644,%s,%s" % [blob, path]])
	var tree: String = _git(repo, ["write-tree"])
	return _git(repo, ["commit-tree", tree, "-p", parent, "-m", message])


## A script of `lines` lines whose lines at `edits` (and the two after)
## mention tokens.
static func _script(name_text: String, lines: int, edits: Array[int]) -> String:
	var out: PackedStringArray = PackedStringArray(["class_name %s" % name_text, "extends RefCounted", ""])
	for line: int in lines:
		var edited: bool = false
		for at: int in edits:
			edited = edited or (line >= at and line < at + 3)
		out.append("func step_%d() -> int:  # read the next token" % line if edited else "func step_%d() -> int:" % line)
		out.append("\treturn %d" % line)
	return "\n".join(out) + "\n"


## git's output (stdout only: a warning must not end up in an oid).
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


func _compared(session: RepoSession) -> bool:
	await get_tree().process_frame
	return await _wait(func() -> bool:
		var info: Dictionary = session.compare_info()
		return String(info.get("state", "")) == "ready" and not bool(info.get("reloading", false)))


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("compare_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## A 3x crop of the left side's section header in `commits`, and the row
## above and below it.
func _crop(file_name: String, commits: CompareCommitList) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var header: int = -1
	for row: int in commits.row_count():
		if commits.kind_at(row) == "left":
			header = row
	if header < 0:
		printerr("compare_screenshots: %s: no left section" % file_name)
		return
	var top: float = commits.row_top(header) - commits.scroll_offset() - 12.0
	var height: float = commits.row_extent(header) + 36.0
	var origin: Vector2 = commits.get_global_position()
	var rect: Rect2i = Rect2i(Rect2(origin + Vector2(0.0, top), Vector2(commits.size.x, height)))
	var image: Image = get_viewport().get_texture().get_image().get_region(rect)
	image.resize(image.get_width() * 3, image.get_height() * 3, Image.INTERPOLATE_NEAREST)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)


## The window, with `popup` (a separate window) drawn in where it shows, or
## at `at` (window coordinates) when given.
func _shot(file_name: String, popup: Window, at_point: Vector2 = Vector2(-1.0, -1.0)) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		var at: Vector2i = popup.position - get_window().position if at_point.x < 0.0 else Vector2i(at_point)
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), at)
	elif popup != null:
		printerr("compare_screenshots: %s: the popup did not open" % file_name)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)
