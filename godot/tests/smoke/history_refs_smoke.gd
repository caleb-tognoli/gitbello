extends SmokeTest
## History's search finds what git resolves and branch and tag names: a tag
## selects its commit (the details' chip marks the text), `HEAD~1` its
## commit, a commit link its hash; a branch only on another branch reads
## "On another branch" and Enter shows All branches with its commit
## selected; a commit no ref reaches reads "Not on any branch". A switch to
## History from the keyboard (View → History included) focuses the search
## field, a click on the switch's button or a mouse pick of View → History
## the list. Builds its own repository in the fixtures
## folder. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("history_refs_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("history-refs")
	var hashes: Dictionary = _build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	page.show_view(WorktreeView.View.HISTORY)
	var history: HistoryView = page.history()
	var session: RepoSession = page.session
	var list: CommitList = history.commit_list()
	var field: FilterField = history.search_field()
	history.set_all_branches(false)
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "main's three commits load: %d" % list.row_count())

	# A tag: its commit is the match, selected, the chip marked.
	field.set_text("v0.8.2")
	expect(await wait_until(func() -> bool: return history.status_text() == "1/1"), "the tag matches: %s" % history.status_text())
	expect(await wait_until(func() -> bool: return _selected(list) == hashes["start"]), "the tag's commit is selected")
	var header: CommitHeader = history.details().header()
	expect(await wait_until(func() -> bool: return header.ref_chips().any(
			func(chip: RefChip) -> bool: return chip.highlight == "v0.8.2")),
			"the details' tag chip marks the text: %s" % _chips(header))

	# HEAD~1 and a commit link.
	field.set_text("HEAD~1")
	expect(await wait_until(func() -> bool: return _selected(list) == hashes["typo"]), "HEAD~1 selects its commit")
	field.set_text("https://github.com/owner/repo/commit/%s" % hashes["typo"])
	expect(await wait_until(func() -> bool: return history.status_text() == "1/1" and _selected(list) == hashes["typo"]),
			"a commit link selects its commit: %s" % history.status_text())

	# A branch only on another branch: the count says so, Enter shows it.
	field.set_text("feature-log")
	expect(await wait_until(func() -> bool: return history.status_text() == tr("On another branch")),
			"the branch is on another branch: %s" % history.status_text())
	expect_eq(list.row_count(), 3, "the current branch stays listed")
	expect(history.has_matches(), "F3 can show it")
	field.focus_text()
	press("Enter")
	expect(await wait_until(func() -> bool: return bool(session.history_info().get("all_branches", false))),
			"Enter shows all branches")
	expect(await wait_until(func() -> bool: return _selected(list) == hashes["login"]),
			"the branch's commit is selected: %s" % _selected(list))
	expect(await wait_until(func() -> bool: return history.status_text() == "1/1"), "it is the match now: %s" % history.status_text())

	# A commit on no branch or tag.
	history.set_all_branches(false)
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "back on the current branch")
	field.set_text(hashes["lost"])
	expect(await wait_until(func() -> bool: return history.status_text() == tr("Not on any branch")),
			"a lost commit is on no branch: %s" % history.status_text())

	# Switching to History: from the keyboard the field, from a click the list.
	field.set_text("")
	var view: WorktreeView = page.active_view()
	page.show_view(WorktreeView.View.CHANGES)
	await get_tree().process_frame
	expect(Actions.run_action(&"view.history"), "the History action runs")
	await get_tree().process_frame
	expect(field.text_box().has_focus(), "a keyboard switch focuses the search field")
	page.show_view(WorktreeView.View.CHANGES)
	await get_tree().process_frame
	expect(Actions.run_action(&"view.next"), "Next view runs")
	await get_tree().process_frame
	expect_eq(page.view, WorktreeView.View.HISTORY, "Next view lands on History")
	expect(field.text_box().has_focus(), "Next view focuses the search field")
	page.show_view(WorktreeView.View.CHANGES)
	await get_tree().process_frame
	view.history_button().pressed.emit()
	await get_tree().process_frame
	expect_eq(page.view, WorktreeView.View.HISTORY, "the button shows History")
	expect(list.has_focus(), "a click keeps the list focused")
	# View → History: picked with the mouse like a click, from the keyboard
	# like the shortcut.
	var bar: AppMenuBar = main.menu_bar()
	bar.labels("View")
	page.show_view(WorktreeView.View.CHANGES)
	await get_tree().process_frame
	expect(bar.menu("View").press_id(&"view.history", true), "View → History is picked with the mouse")
	await get_tree().process_frame
	expect_eq(page.view, WorktreeView.View.HISTORY, "the menu shows History")
	expect(list.has_focus(), "a mouse pick keeps the list focused")
	page.show_view(WorktreeView.View.CHANGES)
	await get_tree().process_frame
	expect(bar.menu("View").press_id(&"view.history"), "View → History is picked from the keyboard")
	await get_tree().process_frame
	expect(field.text_box().has_focus(), "a keyboard pick focuses the search field")
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


func _selected(list: CommitList) -> String:
	return list.hash_at(list.cursor)


## main: Start (tag v0.8.2) → Fix typo → Widget docs; feature-login: Login
## form on Start; a commit reset away from main ("lost").
func _build_repo(repo: String) -> Dictionary:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	var hashes: Dictionary = {}
	hashes["start"] = _commit(repo, "a.txt", "1\n", "Start the app")
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "tag", "-a", "v0.8.2", "-m", "Release"])
	_git(repo, ["checkout", "-q", "-b", "feature-login"])
	hashes["login"] = _commit(repo, "login.txt", "1\n", "Login form")
	_git(repo, ["checkout", "-q", "main"])
	hashes["typo"] = _commit(repo, "a.txt", "2\n", "Fix typo")
	_commit(repo, "docs.txt", "1\n", "Widget docs")
	hashes["lost"] = _commit(repo, "lost.txt", "1\n", "Lost work")
	_git(repo, ["reset", "-q", "--hard", "HEAD~1"])
	return hashes


func _commit(repo: String, file: String, text: String, message: String) -> String:
	write_file(repo.path_join(file), text)
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", message])
	return _git(repo, ["rev-parse", "HEAD"])


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


## The details' chips as "name~highlight", for failure messages.
func _chips(header: CommitHeader) -> String:
	var out: PackedStringArray = []
	for chip: RefChip in header.ref_chips():
		out.append("%s~%s" % [String(chip.label.get("name", "")), chip.highlight])
	return "[%s] (header highlight %s)" % [", ".join(out), header.highlight]
