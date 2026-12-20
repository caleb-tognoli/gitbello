extends "res://tests/visual/menus_screenshots.gd"
## Edit → Undo, Copy ▸ and Open on <host>, in numbered shots with
## the menus drawn in: Edit with nothing to undo, after a discard (and the
## Changes list's menu showing Ctrl+Z on it), after an ignore rule, after
## Ctrl+Z took the rule back; History's commit menu on the unpushed HEAD (no
## Open on GitHub), then on a pushed commit with Copy ▸ beside it and Open on
## GitHub, a pushed branch's, a local branch's, a local tag's (Push tag, no
## Open on GitHub) and a pushed tag's menus; then, with `local-only` (never
## pushed) checked out, Sync ▾ with Create pull request, the
## Repository menu with Push ▸ drawn in and Compare's bar with Pull request
## (main into it; its text and tooltip printed), dark then light; a commit
## file's menu, the menu bar's Commit menu, Edit in Italian and the commit
## menu in the light theme.
## Every menu's items are printed. It pushes tag `v0.9` to the fixture's
## remote and fetches (so the app knows the remote's tags), discards a file,
## adds an ignore rule, pushes a branch `ahead` and points `origin` at
## github.com for the run (all put back at the end): pass --repo=<CLI fixture repo-1> --out=<directory>, with
## GITBELLO_CONFIG set to a scratch config, windowed.


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty():
		printerr("undo_web_screenshots: pass --repo=<repo> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var origin: String = _git(repo, ["remote", "get-url", "origin"])
	_git(repo, ["tag", "v0.9", "HEAD~1"])
	_git(repo, ["push", "--quiet", "origin", "v0.9"])
	_git(repo, ["branch", "-f", "local-only", "HEAD"])
	# `ahead`: one commit ahead of its pushed upstream, for Repository → Push ▸.
	_git(repo, ["push", "--quiet", "origin", "HEAD~1:refs/heads/ahead"])
	_git(repo, ["fetch", "--quiet", "origin"])
	_git(repo, ["branch", "-f", "--track", "ahead", "origin/ahead"])
	_git(repo, ["update-ref", "refs/heads/ahead", "HEAD"])
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	Actions.run_action(&"view.theme_dark")

	var page: RepoTab = _main.open_repo(repo)
	var session: RepoSession = page.session
	# The remotes come with the refs, which can land after the status.
	if not await _wait(func() -> bool: return session.can_fetch() and session.change_count() > 0):
		return
	# Read the remote's tags while origin is the fixture's, then point it at GitHub.
	session.fetch()
	if not await _wait(func() -> bool: return session.tag_on_remote("v0.9") == "same"):
		return
	_git(repo, ["remote", "set-url", "origin", "https://github.com/owner/repo.git"])
	session.refresh()
	if not await _wait(func() -> bool: return session.ref_web_page("refs/heads/main").has("url")):
		return
	print("tags on the remote: v0.9 %s, v1.0 %s" % [session.tag_on_remote("v0.9"), session.tag_on_remote("v1.0")])
	var bar: AppMenuBar = _main.menu_bar()
	await _bar_shot(bar, "Edit", "edit-nothing-to-undo")

	# A discard: Edit → Undo names it, the list's own Undo shows Ctrl+Z.
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	var list: VirtualList = changes.list()
	var tracked: String = ""
	for row: int in list.row_count():
		var entry: Dictionary = list.row(row)
		if String(entry.get("code", "")) != "?" and not bool(entry.get("conflicted", false)):
			tracked = String(entry["path"])
			break
	write_untracked(repo.path_join("notes.log"))
	session.discard_paths(PackedStringArray([tracked]))
	if not await _wait(func() -> bool: return String(session.newest_undo()) == "discard"):
		return
	await _bar_shot(bar, "Edit", "edit-undo-discard")
	if not await _wait(func() -> bool: return session.change_index("notes.log") >= 0):
		return
	list.select_only(session.change_index("notes.log"))
	await get_tree().process_frame
	await _apps("notes.log")
	_anchor = list.get_global_rect().position + Vector2(120, list.row_height() * 0.5)
	list.context_menu_requested.emit(list.cursor, Vector2(120, list.row_height() * 0.5))
	await _shot("changes-menu-undo-discard", changes.context_menu())
	changes.context_menu().hide()

	# An ignore rule on top: Undo takes it back first.
	Actions.run_action(&"changes.ignore_file")
	if not await _wait(func() -> bool: return String(session.newest_undo()) == "ignore_rule"):
		return
	await _bar_shot(bar, "Edit", "edit-undo-ignore-rule")
	Actions.run_action(&"edit.undo")
	if not await _wait(func() -> bool: return String(session.newest_undo()) == "discard"):
		return
	await _bar_shot(bar, "Edit", "edit-after-undo")

	# History: the commit menu with Copy ▸ and Open on GitHub.
	page.show_view(WorktreeView.View.HISTORY)
	var commits: CommitList = page.history().commit_list()
	if not await _wait(func() -> bool: return commits.row_count() >= 3):
		return
	var view: WorktreeView = page.active_view()
	var at: Vector2 = commits.get_screen_position() + Vector2(260, commits.row_height() * 0.5)
	_anchor = commits.get_global_rect().position + Vector2(260, commits.row_height() * 0.5)
	# HEAD is not pushed: no Open on GitHub.
	commits.select_only(0)
	var head: String = commits.hash_at(0)
	if not await _wait(func() -> bool: return String(session.commit_info().get("oid", "")) == head):
		return
	_beside = ""
	view._on_commit_menu(at)
	await _shot("commit-menu-unpushed", view.context_menu())
	view.close_menu()
	commits.select_only(1)
	var oid: String = commits.hash_at(1)
	if not await _wait(func() -> bool: return String(session.commit_info().get("oid", "")) == oid):
		return
	_beside = tr("Copy")
	view._on_commit_menu(at)
	await _shot("commit-menu-copy", view.context_menu())
	view.close_menu()

	# Refs: the pushed current branch, a branch never pushed, a tag.
	for ref: Dictionary in session.branch_refs():
		var ref_name: String = String(ref["name"])
		if not ref_name.begins_with("refs/heads/") or not (bool(ref["is_head"]) or ref_name == "refs/heads/local-only"):
			continue
		view.show_ref_menu({"type": "branch", "name": ref_name, "short": String(ref["short_name"]),
			"commit": String(ref["commit"]), "is_head": bool(ref["is_head"]), "upstream": String(ref["upstream"]),
			"worktree": String(ref["worktree"])}, at)
		await _shot("branch-menu-" + ("pushed" if bool(ref["is_head"]) else "local"), view.context_menu())
		view.close_menu()
	# v1.0 is only local (Push tag, no Open on GitHub); v0.9 was pushed.
	for tag: Dictionary in session.tags():
		var tag_name: String = String(tag["name"])
		view.show_ref_menu({"type": "tag", "name": "refs/tags/" + tag_name, "short": tag_name,
			"commit": String(tag["commit"]), "is_head": false, "upstream": ""}, at)
		await _shot("tag-menu-" + ("pushed" if tag_name == "v0.9" else "local"), view.context_menu())
		view.close_menu()

	# Create pull request on `local-only` (never pushed), checked out: Sync ▾,
	# Repository → Push ▸ (`ahead` is one ahead) and Compare's bar into main,
	# dark then light.
	_git(repo, ["switch", "--quiet", "local-only"])
	session.refresh()
	if not await _wait(func() -> bool: return session.current_branch() == "local-only"):
		return
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		page.show_view(WorktreeView.View.HISTORY)
		await get_tree().process_frame
		var sync: BigButton = view.sync_button()
		_anchor = sync.get_global_rect().position + Vector2(0, sync.size.y)
		view._open_sync_menu()
		await _shot("sync-menu-pull-request-" + theme, view._sync_menu)
		view._sync_menu.hide()
		_beside = tr("Push")
		await _bar_shot(bar, "Repository", "menu-bar-repository-push-" + theme)
		view.open_compare("main", "local-only", false)
		var pr_button: BaseButton = view.compare().bar_button("pull_request")
		if not await _wait(func() -> bool: return pr_button.visible):
			return
		print("compare-bar-%s: %s · %s" % [theme, (pr_button as Button).text, pr_button.tooltip_text.replace("\n", " / ")])
		await _shot("compare-bar-pull-request-" + theme, null)
	Actions.run_action(&"view.theme_dark")
	_git(repo, ["switch", "--quiet", "main"])
	session.refresh()
	if not await _wait(func() -> bool: return session.current_branch() == "main"):
		return
	page.show_view(WorktreeView.View.HISTORY)
	if not await _wait(func() -> bool: return commits.row_count() >= 3):
		return
	commits.select_only(1)

	# A file of the commit: Copy path and Open on GitHub.
	var details: CommitDetails = page.history().details()
	var files: CommitFileList = details.file_list()
	if await _wait(func() -> bool: return files.row_count() > 0):
		files.select_only(0)
		var shown: bool = await _wait(func() -> bool: return not details.diff_panel().shown_path().is_empty())
		if shown and await _apps(files.path_at(0)):
			_anchor = files.get_global_rect().position + Vector2(80, files.row_height() * 0.5)
			_beside = tr("Open in")
			files.context_menu_requested.emit(0, Vector2(80, files.row_height() * 0.5))
			await _shot("commit-file-menu", details.file_menu())
			details.file_menu().hide()

	# The menu bar's Commit menu, with Copy ▸ beside it.
	_beside = tr("Copy")
	await _bar_shot(bar, "Commit", "menu-bar-commit")

	# Italian: Edit → Undo follows the language.
	TranslationServer.set_locale("it")
	await get_tree().process_frame
	await _bar_shot(bar, "Edit", "edit-undo-italian")
	TranslationServer.set_locale("en")

	# Light theme: the commit menu.
	Actions.run_action(&"view.theme_light")
	await get_tree().process_frame
	_anchor = commits.get_global_rect().position + Vector2(260, commits.row_height() * 0.5)
	_beside = tr("Copy")
	view._on_commit_menu(at)
	await _shot("commit-menu-light", view.context_menu())
	view.close_menu()

	Actions.run_action(&"edit.undo")
	await _wait(func() -> bool: return session.change_index(tracked) >= 0)
	while _main.tab_count() > 0:
		_main.close_tab(0)
	_git(repo, ["remote", "set-url", "origin", origin])
	_git(repo, ["push", "--quiet", "origin", ":refs/tags/v0.9"])
	_git(repo, ["tag", "-d", "v0.9"])
	_git(repo, ["branch", "-D", "local-only"])
	_git(repo, ["push", "--quiet", "origin", ":refs/heads/ahead"])
	_git(repo, ["branch", "-D", "ahead"])
	DirAccess.remove_absolute(repo.path_join("notes.log"))
	get_tree().quit(0)


## Opens menu bar menu `title` and shoots it.
func _bar_shot(bar: AppMenuBar, title: String, file_name: String) -> void:
	var index: int = -1
	for i: int in AppMenuBar.MENUS.size():
		if String(AppMenuBar.MENUS[i][0]) == title:
			index = i
	var popup: ActionMenu = bar.menu(title)
	bar.labels(title)
	_anchor = Vector2(8 + 60 * index, bar.size.y)
	popup.popup(Rect2i(Vector2i(bar.get_screen_position()) + Vector2i(_anchor), Vector2i.ZERO))
	await _shot(file_name, popup)
	popup.hide()


static func write_untracked(path: String) -> void:
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string("log\n")
	file.close()


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
