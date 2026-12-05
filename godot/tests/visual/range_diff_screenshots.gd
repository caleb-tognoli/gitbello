extends Node
## Captures Compare's Versions mode in numbered shots, dark then light, on a
## repository built in `<work>`: `topic` pushed, then rebased onto a `main`
## that moved ("Add e" kept, "Add g" dropped, "Edit long" edited in its line
## and message, "Add x" added). Shots: old ⇄ topic in Changes with the
## switch (2x crop of the bar), Versions with All changes, the edited
## commit's long.txt and Message interdiffs, the dropped commit (2x crop of
## the list's chips), Sync ▾ with Compare versions and what it opens, the
## undo strip's Compare after a reword (2x crop) and what it opens; each
## shot prints the list's rows with their pairs and the files. Pass
## --work=<empty dir> --out=<directory> and launch windowed with
## GITBELLO_CONFIG set to a scratch file. It rewords and undoes a commit
## there.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const LONG: String = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n"

var _out: String = ""
var _step: int = 1


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("range_diff_screenshots: pass --work=<empty dir> --out=<directory> with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = _build(work)
	get_window().content_scale_factor = 1.0
	get_window().size = Vector2i(1400, 860)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.default_base() == "origin/main"):
		return
	var worktree: WorktreeView = page.active_view()
	var compare: CompareView = worktree.compare()
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		# Changes: the switch in the bar.
		worktree.open_compare("old", "topic", false)
		if not await _compared(session):
			return
		await _shot("changes-" + mode, null)
		await _crop("switch-" + mode, compare.bar_button("left").get_parent() as Control, 2)
		# Versions: the pairs under All changes.
		Actions.run_action(&"compare.versions")
		if not await _wait(func() -> bool: return compare.shows_versions()) or not await _compared(session):
			return
		var commits: CompareCommitList = compare.commit_list()
		_print_rows(commits)
		await _shot("versions-" + mode, null)
		# The edited commit: long.txt's interdiff, then its message.
		commits.select_only(_row(commits, "Edit long"))
		var files: CompareFileList = compare.file_list()
		if not await _wait(func() -> bool: return bool(session.compare_info().get("interdiff", false)) \
				and files.row_count() == 2):
			return
		files.select_only(1)
		if not await _diff_shown(compare, session, "long.txt"):
			return
		_print_files(files)
		await _shot("edited-file-" + mode, null)
		files.select_only(0)
		if not await _diff_shown(compare, session, ".git/message"):
			return
		await _shot("edited-message-" + mode, null)
		# The dropped commit: dimmed, its own file.
		commits.select_only(_row(commits, "Add g"))
		if not await _wait(func() -> bool: return not bool(session.compare_info().get("interdiff", true)) \
				and String(session.compare_info().get("focus_state", "")) == "ready"):
			return
		await _shot("dropped-" + mode, null)
		await _crop("chips-" + mode, commits, 2)
		# Sync ▾: topic diverged from origin/topic by your own rebase.
		worktree._open_sync_menu()
		var below: Rect2 = worktree.sync_button().get_global_rect()
		await _shot("sync-menu-" + mode, worktree._sync_menu, Vector2(below.position.x, below.end.y))
		for item: int in worktree._sync_menu.item_count:
			print("  menu: ", worktree._sync_menu.get_item_text(item))
		print("  Compare versions: ", worktree._sync_explanation(&"sync.compare_versions"))
		worktree._sync_menu.hide()
		Actions.run_action(&"sync.compare_versions")
		if not await _wait(func() -> bool: return String(compare.shown_request().get("left", "")) == "origin/topic") \
				or not await _compared(session):
			return
		_print_rows(commits)
		await _shot("sync-versions-" + mode, null)
		# The undo strip after a reword: Compare opens before and after.
		Actions.run_action(&"compare.close")
		var head: String = String(session.status().get("oid", ""))
		worktree.show_in_history(head, true)
		if not await _wait(func() -> bool: return String(page.commit_target().get("hash", "")) == head):
			return
		Actions.run_action(&"commit.reword")
		var form: FormDialog = worktree.ops().form()
		if not await _wait(func() -> bool: return form.visible):
			return
		(form.field("summary") as LineEdit).text = "Add x, reworded"
		form.revalidate()
		form.submit()
		if not await _wait(func() -> bool: return Actions.is_enabled(&"commit.compare_versions")):
			return
		worktree.show_view(WorktreeView.View.CHANGES)
		var box: CommitBox = worktree.changes().commit_box()
		await _shot("undo-strip-" + mode, null)
		await _crop("undo-strip-crop-" + mode, box.undo_strip(), 2)
		box.undo_compare_button().pressed.emit()
		if not await _wait(func() -> bool: return compare.shows_versions()) or not await _compared(session):
			return
		_print_rows(commits)
		await _shot("undo-versions-" + mode, null)
		Actions.run_action(&"compare.close")
		Actions.run_action(&"commit.undo")
		if not await _wait(func() -> bool: return String(session.status().get("oid", "")) == head):
			return
	Actions.run_action(&"view.theme_dark")
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## Builds `<work>/repo` with its remote `<work>/remote.git`; returns the repo.
func _build(work: String) -> String:
	var repo: String = work.path_join("repo")
	var remote: String = work.path_join("remote.git")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(work, ["init", "-q", "--bare", "-b", "main", remote])
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Shots"])
	_git(repo, ["config", "user.email", "shots@example.com"])
	_git(repo, ["remote", "add", "origin", remote])
	_commit(repo, "long.txt", LONG, "Base")
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_git(repo, ["checkout", "-q", "-b", "topic"])
	var e: String = _commit(repo, "e.txt", "e\n", "Add e")
	_commit(repo, "g.txt", "g\n", "Add g")
	_commit(repo, "long.txt", LONG.replace("5\n", "five\n"), "Edit long")
	_git(repo, ["tag", "old"])
	_git(repo, ["push", "-q", "-u", "origin", "topic"])
	_git(repo, ["checkout", "-q", "main"])
	_commit(repo, "main.txt", "main\n", "Main moves on")
	_git(repo, ["push", "-q", "origin", "main"])
	_git(repo, ["checkout", "-q", "-B", "topic", "main"])
	_git(repo, ["branch", "-q", "--set-upstream-to", "origin/topic"])
	_git(repo, ["cherry-pick", e])
	_commit(repo, "long.txt", LONG.replace("5\n", "FIVE\n"), "Edit long\n\nLouder now")
	_commit(repo, "x.txt", "x\n", "Add x")
	_git(repo, ["remote", "set-head", "origin", "main"])
	return repo


func _commit(repo: String, file: String, text: String, message: String) -> String:
	var handle: FileAccess = FileAccess.open(repo.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", message])
	return _git(repo, ["rev-parse", "HEAD"])


func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


## The commit row whose subject is `subject`, or -1.
func _row(commits: CompareCommitList, subject: String) -> int:
	for row: int in commits.row_count():
		if commits.kind_at(row) == "commit" and String(commits.commit_at(row)["subject"]) == subject:
			return row
	return -1


func _print_rows(commits: CompareCommitList) -> void:
	print("  header: ", commits.versions_text())
	for row: int in commits.row_count():
		if commits.kind_at(row) == "commit":
			var data: Dictionary = commits.commit_at(row)
			print("  %s [%s]%s" % [String(data["subject"]), String(data.get("pair", "")),
					" (dimmed)" if commits.is_row_dimmed(row) else ""])


func _print_files(files: CompareFileList) -> void:
	for row: int in files.row_count():
		var data: Dictionary = files.row(row)
		print("  file: ", String(data.get("label", data.get("path", ""))))


func _diff_shown(compare: CompareView, session: RepoSession, path: String) -> bool:
	return await _wait(func() -> bool:
		var diff: Dictionary = session.compare_diff_info()
		return String(diff.get("state", "")) == "ready" and String(diff.get("path", "")) == path \
				and compare.diff_panel().view().row_count() > 0)


func _compared(session: RepoSession) -> bool:
	await get_tree().process_frame
	return await _wait(func() -> bool:
		var info: Dictionary = session.compare_info()
		return String(info.get("state", "")) == "ready" and not bool(info.get("reloading", false)))


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("range_diff_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## A `scale`x crop of `control`.
func _crop(file_name: String, control: Control, scale: int) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var rect: Rect2i = Rect2i(control.get_global_rect())
	var image: Image = get_viewport().get_texture().get_image().get_region(rect)
	image.resize(image.get_width() * scale, image.get_height() * scale, Image.INTERPOLATE_NEAREST)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)


## The window, with `popup` (a separate window) drawn in at `at` (its
## top-left in the window; the OS may have moved the real one).
func _shot(file_name: String, popup: Window, at: Vector2 = Vector2.ZERO) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), Vector2i(at))
	elif popup != null:
		printerr("range_diff_screenshots: %s: the popup did not open" % file_name)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)
