extends SmokeTest
## The version Search reads (docs/SEARCH.md, "The version"): the button at the
## field's left end and the chip after the preview's path; Alt+Up's picker with
## a branch, a tag, a commit typed as a revision (Enter before git answered, or
## dropped by closing), one git does not know, the current commit listed when
## it is not a recent one; no match naming the version; Replace greyed; Search
## in from Compare on a branch; a deleted branch giving way to the working copy
## with its toast once Search shows, and a saved commit that is gone. In a
## repository of its own. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const RELEASE: String = "refs/heads/release/2.4"


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("search_version_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("search-version")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready() and session.branch_refs().size() == 2),
			"the repository loads")
	var view: WorktreeView = page.active_view()
	var search: SearchView = view.search()
	var button: VersionButton = search.version_button()
	var chip: VersionChip = search.version_chip()
	var picker: ComparePicker = button.picker()

	# The working copy.
	view.show_view(WorktreeView.View.CHANGES)
	expect(not Actions.is_enabled(&"view.version"), "Choose version… needs the field")
	Actions.run_action(&"search.open")
	await _search(search, "text")
	expect_eq(search.field().lead_button(), button, "the version's button leads the field")
	expect(not button.button_pressed and not chip.visible, "plain on the working copy, no chip")
	expect_eq(_first_line(session), "working text", "its text")

	# A branch, from Alt+Up.
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"view.version")), "the field has the focus")
	press("Alt+Up")
	expect(await wait_until(func() -> bool: return picker.visible), "Alt+Up opens the picker")
	expect(picker.choose_row("release/2.4"), "the branch is listed: %s" % ", ".join(picker.row_labels()))
	await _settle(search)
	expect_eq(search.searched_rev(), RELEASE, "the branch is searched, by its full name")
	expect(button.button_pressed and chip.visible and chip.text == "release/2.4", "the button is on, the chip names it")
	expect_eq(_first_line(session), "release text", "its text")
	expect_eq(Actions.disabled_reason(&"search.replace"), tr("Not the working copy"), "Replace is greyed")
	await _search(search, "nowhere")
	expect_eq(search.empty_state().title(), tr("No matches in %s") % "release/2.4", "no match names it")
	await _search(search, "text")

	# Typing filters; what git does not know lists nothing and changes nothing.
	chip.pressed.emit()
	expect(await wait_until(func() -> bool: return picker.visible), "the chip opens the picker")
	expect_eq(picker.selected_label(), "release/2.4", "on the version searched")
	picker.set_filter("no-such-thing")
	picker.choose_selected()
	expect(await wait_until(func() -> bool: return not picker.is_looking_up()), "git answers")
	expect(picker.visible and picker.row_labels().is_empty(), "an unknown revision lists nothing")
	picker.hide()
	expect_eq(search.searched_rev(), RELEASE, "and closing keeps the version")

	# A revision git knows is its commit, even with Enter pressed first.
	button.open_picker()
	picker.set_filter("release/2.4~1")
	picker.choose_selected()
	picker.hide()
	await get_tree().create_timer(0.4).timeout
	button.open_picker()
	expect(await wait_until(func() -> bool: return picker.visible), "it opens again")
	expect_eq(search.searched_rev(), RELEASE, "closing drops an Enter that waits")
	picker.set_filter("release/2.4~1")
	expect(await wait_until(func() -> bool: return picker.row_labels().size() == 1), "its commit is listed")
	expect(picker.row_labels()[0].begins_with("Start the release  "), "by subject and hash: %s" % picker.row_labels())
	picker.set_filter("release/2.4^")
	picker.choose_selected()
	expect(await wait_until(func() -> bool: return not picker.visible), "Enter takes the commit once found")
	await _settle(search)
	var started: String = _git(repo, ["rev-parse", "release/2.4~1"])
	expect_eq(search.searched_rev(), started, "that commit is searched")
	expect_eq(chip.text, "Start the release", "named by its subject")
	button.open_picker()
	expect_eq(picker.selected_label(), "Start the release", "the current commit is listed among the recent ones")
	picker.set_filter(_git(repo, ["rev-parse", "main"]).left(9))
	expect(await wait_until(func() -> bool: return not picker.is_looking_up()), "git answers for a hash")
	expect_eq(picker.row_labels(), PackedStringArray(["Add main"]), "a recent commit's hash lists it once")

	# A tag.
	picker.set_filter("v1")
	expect(picker.choose_row("v1"), "the tag is listed")
	await _settle(search)
	expect_eq(search.searched_rev(), "refs/tags/v1", "the tag is searched")
	expect_eq(_first_line(session), "main text", "its text")

	# From Compare's files with a branch on the right.
	view.open_compare("main", "release/2.4", false)
	expect(await wait_until(func() -> bool: return String(session.compare_info().get("state", "")) == "ready"),
			"the comparison loads")
	expect_eq((view.search_in_scope() as Dictionary).get("oid", ""), RELEASE, "Search in ▸ names the branch")
	SearchIn.request("a.txt")
	await _settle(search)
	expect_eq(search.searched_rev(), RELEASE, "and follows it")

	# The branch goes while another view shows.
	view.show_view(WorktreeView.View.CHANGES)
	_git(repo, ["branch", "-D", "release/2.4"])
	session.refresh()
	expect(await wait_until(func() -> bool: return search.searched_rev().is_empty()), "the working copy instead")
	var gone: String = tr("%s is gone") % "release/2.4"
	expect(not main.toasts().toast_texts().has(gone), "no toast yet")
	view.show_view(WorktreeView.View.SEARCH)
	expect(main.toasts().toast_texts().has(gone), "Search says so once it shows: %s" % [main.toasts().toast_texts()])
	expect(await wait_until(func() -> bool: return search.can_replace() and not chip.visible), "and can replace again")
	expect_eq(_first_line(session), "working text", "in the working copy's text")

	# A last search on a commit that is gone.
	view.close_search()
	Core.set_search_state(session.repo_path(), "text", PackedStringArray(),
			{"oid": "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef", "subject": "Lost"})
	var again: SearchView = SearchView.new()
	add_child(again)
	again.session = session
	again.open()
	expect_eq(again.version_button().shown_spec().left(8), "deadbeef", "the saved commit")
	expect(await wait_until(func() -> bool: return again.searched_rev().is_empty()), "gives way to the working copy")
	again.close()
	again.queue_free()
	Core.set_search_state(session.repo_path(), "", PackedStringArray(), {})
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


func _search(search: SearchView, text: String) -> void:
	search.field().set_text(text)
	await _settle(search)


## Waits for the search and its preview.
func _settle(search: SearchView) -> void:
	search.run_now()
	expect(await wait_until(func() -> bool:
		return String(search.session.repo_search_info().get("state", "")) in ["done", "error"] \
				and String(search.session.repo_search_preview_info().get("state", "")) != "loading"), "the search ends")
	await get_tree().process_frame


## The first matching line's text.
func _first_line(session: RepoSession) -> String:
	for row: Dictionary in session.repo_search_rows(0, 5):
		if String(row.get("kind", "")) == "line":
			return String(row.get("text", ""))
	return ""


## `main` with tag `v1` and an uncommitted edit; `release/2.4` two commits on.
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("a.txt"), "main text\n")
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", "Add main"])
	_git(repo, ["tag", "v1"])
	_git(repo, ["switch", "-q", "-c", "release/2.4"])
	_git(repo, ["commit", "-q", "--allow-empty", "-m", "Start the release"])
	write_file(repo.path_join("a.txt"), "release text\n")
	_git(repo, ["commit", "-q", "-a", "-m", "Change the text"])
	_git(repo, ["switch", "-q", "main"])
	write_file(repo.path_join("a.txt"), "working text\n")


func _git(repo: String, args: Array) -> String:
	var full: PackedStringArray = PackedStringArray(["-C", repo, "-c", "user.name=Ada", "-c",
			"user.email=ada@example.com", "-c", "core.autocrlf=false"])
	full.append_array(PackedStringArray(args))
	var output: Array = []
	expect_eq(OS.execute("git", full, output), 0, "git %s" % " ".join(PackedStringArray(args)))
	return String(output[0]).strip_edges() if not output.is_empty() else ""
