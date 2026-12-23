extends SmokeTest
## The Git log tab (docs/GIT_LOG.md): a push and a rejected one with their
## object, commands and output, the background fold (opened, then hidden from
## the options), the Failed chip, the filter over output with its marks, the
## repository picker, the checks' fold, Copy, an error toast's Show in Git
## log (through a filter that hides it) and Clear log…. Builds its own
## repository under the fixtures folder. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("git_log_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("git log repo")
	var remote: String = fixtures.path_join("git log remote.git")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(fixtures, ["init", "-q", "--bare", "-b", "main", remote])
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("notes.txt"), "one\n")
	_git(repo, ["add", "notes.txt"])
	_git(repo, ["commit", "-q", "-m", "Start"])
	_git(repo, ["remote", "add", "origin", remote])
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_git(repo, ["commit", "-q", "--allow-empty", "-m", "Second"])

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	while main.tab_bar().tab_count > 0:
		main.close_tab(0)
	Core.clear_git_log()
	var page: RepoTab = main.open_repo(repo)
	expect(await wait_until(func() -> bool: return page.session.is_ready() and page.session.can_push()), "the repository opens")
	expect(Actions.run_action(&"sync.push"), "a push starts")

	var copied: Array[String] = []
	var saved_clipboard: Callable = GitLogPage.clipboard
	GitLogPage.clipboard = func(value: String) -> void: copied.append(value)
	expect(Actions.run_action(&"view.git_log"), "View → Git log runs")
	var log_page: GitLogPage = main.git_log()
	expect(main.has_page_tab(&"git_log") and log_page.is_visible_in_tree(), "the Git log opens as a tab")
	var list: GitLogList = log_page.list()
	expect(await wait_until(func() -> bool: return _row(list, "Push · main") >= 0), "the push is listed: %s" % [list.texts()])
	expect(await wait_until(func() -> bool: return _row(list, " in background") >= 0), "with the background work folded")

	# The details of the push: its command stands out, the checks fold.
	list.select_only(_row(list, "Push · main"))
	var details: GitLogDetails = log_page.details()
	expect(await wait_until(func() -> bool: return String(log_page.selected().get("state", "")) == "ok"), "the push ends")
	expect(await wait_until(func() -> bool: return details.text().contains("git push")), "its command shows: %s" % details.text())
	expect_eq(details.title_text(), "Push main", "named by its verb and object")
	expect(await wait_until(func() -> bool: return list.texts()[0] == "Today"), "under its day: %s" % [list.texts()])
	details.copy_button().pressed.emit()
	expect(not copied.is_empty() and copied[-1].contains("git push"), "Copy takes the commands")
	expect(Actions.run_action(&"git_log.copy_commands"), "Copy commands runs")
	expect(log_page.row_menu().fill(GitLogPage.ROW_MENU) == 3, "a finished action's menu has no Stop")

	# The background fold.
	var rows: int = list.row_count()
	list.select_only(_row(list, " in background"))
	expect_eq(details.title_text(), "Push main", "a fold leaves the details")
	expect(list.toggle_fold(_row(list, " in background")), "the fold opens")
	expect(list.row_count() > rows, "in place: %s" % [list.texts()])
	var options: OptionsPopover = log_page.filter_field().options_popover()
	options.set_value("background", "hidden")
	options.changed.emit("background", "hidden")
	expect(_row(list, " in background") < 0, "Background: Hidden leaves actions alone: %s" % [list.texts()])

	# A push the remote refuses.
	var hook: String = remote.path_join("hooks/pre-receive")
	write_file(hook, "#!/bin/sh\necho 'branch is frozen' >&2\nexit 1\n")
	if OS.get_name() != "Windows":
		OS.execute("chmod", PackedStringArray(["+x", hook]))
	_git(repo, ["commit", "-q", "--allow-empty", "-m", "Third"])
	main.open_repo(repo)
	page.session.refresh()
	expect(await wait_until(func() -> bool: return page.session.can_push()), "there is a commit to push")
	expect(Actions.run_action(&"sync.push"), "the second push starts")
	expect(await wait_until(func() -> bool: return _details_button(main.toasts()) != null), "it fails with a toast")
	log_page.filter_field().set_text("nothing has this")
	_details_button(main.toasts()).pressed.emit()
	await get_tree().process_frame
	var error: ErrorDetails = null
	for child: Node in main.toasts().get_children():
		if child is ErrorDetails:
			error = child as ErrorDetails
	expect(error != null and error.form().button_texts().has("Show in Git log"), "Details offers Show in Git log")
	if error != null:
		error.form().alternative_button().pressed.emit()
	await get_tree().process_frame
	expect(log_page.is_visible_in_tree(), "it opens the tab")
	expect_eq(String(log_page.selected().get("state", "")), "failed", "at the action that failed")
	expect(log_page.filter_field().text().is_empty(), "past the filter that hid it")
	expect(details.text().contains("branch is frozen"), "with what the remote said: %s" % details.text())

	# Filters.
	log_page.failed_chip().button_pressed = true
	expect_eq(list.row_count(), 2, "Failed lists the failure under its day: %s" % [list.texts()])
	log_page.failed_chip().button_pressed = false
	log_page.filter_field().set_text("branch is frozen")
	expect_eq(list.row_count(), 2, "the filter reads the output: %s" % [list.texts()])
	log_page.filter_field().set_text("nothing has this")
	expect(log_page.empty_state().visible and log_page.selected().is_empty(), "no match says so")
	log_page.clear_filters()
	expect_eq(String(log_page.selected().get("state", "")), "failed", "the failed push is back with the rows")
	log_page.picker().get_popup().about_to_popup.emit()
	var listed: PackedStringArray = PackedStringArray()
	for i: int in log_page.picker().item_count:
		listed.append(log_page.picker().get_item_text(i))
	expect(listed[0] == "All repositories" and listed.has("git log repo"), "the picker lists the repository: %s" % [listed])

	# Clear log….
	expect(Actions.run_action(&"git_log.clear"), "Clear log… asks")
	expect(main.clear_git_log_form().visible and list.row_count() > 0, "first")
	main.clear_git_log_form().submit()
	expect_eq(list.row_count(), 0, "then the log is empty")
	expect(log_page.empty_state().visible and log_page.selected().is_empty(), "and the page says so")

	GitLogPage.clipboard = saved_clipboard
	Core.set_repo_ui_state(GitLogPage.STATE_KEY, "hide_background", 0)
	main.queue_free()
	await get_tree().process_frame


## The first row whose text has `part`, or -1.
func _row(list: GitLogList, part: String) -> int:
	var texts: PackedStringArray = list.texts()
	for i: int in texts.size():
		if texts[i].contains(part):
			return i
	return -1


func _details_button(toasts: Toasts) -> Button:
	for node: Node in toasts.find_children("*", "Button", true, false):
		if (node as Button).tooltip_text == "Details":
			return node as Button
	return null


func _git(dir: String, args: Array[String]) -> void:
	var all: PackedStringArray = PackedStringArray(["-C", dir])
	all.append_array(PackedStringArray(args))
	var output: Array = []
	if OS.execute("git", all, output, true) != 0:
		_fail("git %s: %s" % [" ".join(all), "".join(output)])
