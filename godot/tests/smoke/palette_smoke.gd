extends SmokeTest
## The command palette's files and recent picks (UX.md § Command palette) on
## a repository built here in the fixtures folder: a search lists tracked and
## changed files once the tracked list lands; a file opens in Files, a
## deleted one its row in Changes, clearing a filter that hides it and
## opening the Folded files group that folds it; picks lead the empty palette
## above a line, newest first, and rank a little higher while
## searching; a search's last row, Search files for 'text', opens Search on
## it. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("palette_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("palette-files")
	_build_repo(repo)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	# The worktree list too: until it lands, the key is the path as opened.
	expect(await wait_until(func() -> bool: return session.is_ready() and session.change_index("src/app/main.gd") >= 0 \
			and not session.main_worktree().is_empty()), "the repository loads")
	var view: WorktreeView = page.active_view()
	var palette: CommandPalette = main.palette()
	var key_prefix: String = "file:%s:" % page.key()

	# A tracked file: listed once the tracked files land, with its folder as
	# the detail; it opens in Files.
	palette.open()
	palette.set_query("guide")
	expect(await wait_until(func() -> bool: return "guide.md" in palette.visible_labels()),
			"the tracked file is listed once the list lands: %s" % palette.visible_labels())
	expect_eq(palette.visible_labels()[0], "guide.md", "first, as the best match")
	expect_eq(palette.visible_details()[0], "docs", "its folder is the detail")
	palette.run_selected()
	expect(not palette.visible, "running it closes the palette")
	expect_eq(view.view, WorktreeView.View.FILES, "a file opens in Files")
	expect_eq(view.files_view().current_path(), "docs/guide.md", "that file")
	expect_eq(Core.palette_recent()[0], key_prefix + "docs/guide.md", "the pick is remembered first")

	# A changed file too.
	view.show_view(WorktreeView.View.CHANGES)
	palette.open()
	palette.set_query("main.gd")
	expect_eq(palette.visible_labels().slice(0, 1), PackedStringArray(["main.gd"]),
			"the changed file: %s" % palette.visible_labels())
	palette.run_selected()
	expect_eq([view.view, view.files_view().current_path()], [WorktreeView.View.FILES, "src/app/main.gd"],
			"a changed file opens in Files too")

	# A deleted one shows in Changes, hidden by the filter: picking it clears
	# the filter.
	var changes: ChangesView = view.changes()
	changes.filter_field().set_text("todo")
	expect(await wait_until(func() -> bool: return session.change_index("old.lock") < 0),
			"the filter hides old.lock")
	palette.open()
	palette.set_query("old.lock")
	expect_eq(palette.visible_labels().slice(0, 1), PackedStringArray(["old.lock"]),
			"the deleted file: %s" % palette.visible_labels())
	palette.run_selected()
	expect_eq(view.view, WorktreeView.View.CHANGES, "a deleted file shows in Changes")
	expect_eq(changes.filter_field().text(), "", "picking it clears the filter")
	expect_eq(changes.current_path(), "old.lock", "and selects it")

	# Folded: picking it opens its group.
	var groups: Array[Dictionary] = [{"name": "Lockfiles", "patterns": PackedStringArray(["*.lock"]), "on": true}]
	expect_eq(session.set_global_folded(groups), "", "a lockfile group saves")
	var folded: Callable = func() -> bool:
		return session.change_index("old.lock") < 0 and not session.change_group_of("old.lock").is_empty()
	expect(await wait_until(folded), "the lockfile folds under a closed group")
	palette.open()
	palette.set_query("old.lock")
	palette.run_selected()
	expect_eq(changes.current_path(), "old.lock", "picking it opens the group and selects it")
	expect_eq(session.set_global_folded([] as Array[Dictionary]), "", "the group is removed again")
	palette.open()
	palette.set_query("deps.lock")
	palette.run_selected()
	expect_eq(view.files_view().current_path(), "deps.lock", "a new file opens in Files")

	# An action picked from the palette joins the recent picks.
	palette.open()
	palette.set_query("view: history")
	expect_eq(palette.visible_labels().slice(0, 1), PackedStringArray(["View: History"]), "the action is found")
	palette.run_selected()
	expect(await wait_until(func() -> bool: return view.view == WorktreeView.View.HISTORY), "it runs")
	expect_eq(Core.palette_recent()[0], "action:view.history", "and is remembered first")

	# No search text: the recent picks lead, newest first, above a line.
	palette.open()
	var labels: PackedStringArray = palette.visible_labels()
	expect(palette.recent_rows() >= 3, "at least the three picks lead: %d" % palette.recent_rows())
	expect_eq(labels.slice(0, 3), PackedStringArray(["View: History", "deps.lock", "old.lock"]),
			"newest first, each once: %s" % labels.slice(0, 8))
	expect(labels.slice(palette.recent_rows()).count("View: History") == 0, "a recent pick is not listed twice")
	expect(palette.recent_rows() <= CommandPalette.RECENT_SHOWN, "at most %d" % CommandPalette.RECENT_SHOWN)

	# Searching: a recent pick ranks a little higher than its plain score.
	palette.set_query("history")
	expect_eq(palette.visible_labels().slice(0, 1), PackedStringArray(["View: History"]),
			"the recent pick comes first: %s" % palette.visible_labels().slice(0, 5))
	palette.close()

	# A recent file that is gone is left out.
	DirAccess.remove_absolute(repo.path_join("deps.lock"))
	session.refresh()
	expect(await wait_until(func() -> bool: return session.change_index("deps.lock") < 0), "deps.lock is gone")
	palette.open()
	expect(not palette.visible_labels().slice(0, palette.recent_rows()).has("deps.lock"),
			"a file that no longer exists is not a recent pick: %s" % palette.visible_labels().slice(0, 6))
	palette.close()

	# A command ranks on its own label too, whole words first, and on its
	# English texts in another language.
	palette.open()
	palette.set_query("shelve")
	expect(palette.visible_labels()[0].begins_with("Shelves: Shelve"),
			"\"shelve\" lists Shelve… first: %s" % palette.visible_labels().slice(0, 5))
	palette.set_query("history")
	var of_history: int = 0
	for label: String in palette.visible_labels().slice(0, 8):
		of_history += int(label.contains("History"))
	expect(of_history >= 7, "a category still lists its commands: %s" % palette.visible_labels().slice(0, 8))
	palette.close()
	var language: String = TranslationServer.get_locale()
	L10n.set_choice("it")
	palette.open()
	palette.set_query("rename shelf")
	expect_eq(palette.visible_labels().slice(0, 1),
			PackedStringArray(["%s: %s" % [Actions.get_action(&"shelf.rename").category, Actions.get_action(&"shelf.rename").label]]),
			"English finds the command in Italian: %s" % palette.visible_labels().slice(0, 5))
	expect(not palette.visible_labels()[0].contains("Rename"), "shown in Italian")
	palette.close()
	L10n.set_choice(language)

	# Search files for 'text': the last row, alone when nothing else matches,
	# none while picking a file.
	palette.open()
	palette.set_query("guide")
	labels = palette.visible_labels()
	expect_eq(labels[labels.size() - 1], "Search files for 'guide'", "the last row searches the files: %s" % labels)
	palette.set_query("zqxjv")
	expect_eq(palette.visible_labels(), PackedStringArray(["Search files for 'zqxjv'"]), "alone when nothing matches")
	palette.run_selected()
	expect_eq(view.view, WorktreeView.View.SEARCH, "it opens Search")
	expect_eq(view.search().field().text(), "zqxjv", "on that text")
	palette.open_files(func(_path: String) -> void: pass)
	palette.set_query("guide")
	expect(not "Search files for 'guide'" in palette.visible_labels(), "not while picking a file")
	palette.close()

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join("docs"))
	DirAccess.make_dir_recursive_absolute(repo.path_join("src/app"))
	DirAccess.make_dir_recursive_absolute(repo.path_join("notes"))
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("README.md"), "readme\n")
	write_file(repo.path_join("docs/guide.md"), "guide\n")
	write_file(repo.path_join("src/app/main.gd"), "main\n")
	write_file(repo.path_join("old.lock"), "old\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "first"])
	write_file(repo.path_join("src/app/main.gd"), "changed\n")
	write_file(repo.path_join("notes/todo.txt"), "todo\n")
	write_file(repo.path_join("deps.lock"), "lock\n")
	DirAccess.remove_absolute(repo.path_join("old.lock"))


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
