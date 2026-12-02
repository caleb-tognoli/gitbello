extends SmokeTest
## Untrusted folders (UX.md): a repository git refuses for its owner shows
## "Not trusted" with Trust on Home's row and Trust this folder in its tab;
## trusting it opens the tab and reads the row again. git's
## `GIT_TEST_ASSUME_DIFFERENT_OWNER` makes it refuse every folder as if
## another account owned it; the trust goes to the run's scratch
## `GIT_CONFIG_GLOBAL`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const ASSUME_OTHER_OWNER: String = "GIT_TEST_ASSUME_DIFFERENT_OWNER"


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("trust_folder_smoke: no --fixtures, skipped")
		return
	expect(not OS.get_environment("GIT_CONFIG_GLOBAL").is_empty(), "the smoke run sets GIT_CONFIG_GLOBAL")
	if OS.get_environment("GIT_CONFIG_GLOBAL").is_empty():
		return
	# A folder of its own, so no other test's repository is refused or trusted.
	var repo: String = fixtures.path_join("untrusted repo")
	DirAccess.make_dir_recursive_absolute(repo)
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo, "init", "-q", "-b", "main"]), output, true)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	while main.tab_count() > 0:
		main.close_tab(0)
	await get_tree().process_frame
	OS.set_environment(ASSUME_OTHER_OWNER, "1")
	await _check(main, repo)
	OS.unset_environment(ASSUME_OTHER_OWNER)
	main.queue_free()
	await get_tree().process_frame


func _check(main: Main, repo: String) -> void:
	var home: Home = main.home()
	Core.library_add(repo)
	expect(await wait_until(func() -> bool: return _status_text(home, repo).contains("Not trusted")),
			"Home's row says Not trusted")
	expect(_row_button(home, repo, "Trust") != null, "the row offers Trust")
	var tab: RepoTab = main.open_repo(repo)
	expect(tab != null, "the untrusted repository gets a tab")
	if tab == null:
		return
	expect(await wait_until(func() -> bool: return main.current_view() != null and main.current_view().can_trust()),
			"the tab offers Trust this folder")
	var view: WorktreeView = main.current_view()
	var label: Label = view.find_child("ErrorLabel", true, false) as Label
	expect(label != null and label.text.contains("Not trusted"), "the tab says Not trusted")
	expect(label != null and label.text.contains(WorktreeView.UNTRUSTED_TEXT), "the tab says why")
	expect(Actions.is_visible(&"repo.trust_folder") and Actions.is_enabled(&"repo.trust_folder"),
			"Trust this folder is in the palette")
	var button: Button = view.find_child("TrustButton", true, false) as Button
	expect(button != null and button.is_visible_in_tree(), "the Trust this folder button shows")
	if button == null:
		return
	button.pressed.emit()
	expect(await wait_until(func() -> bool: return not view.has_error()), "trusting opens the repository")
	expect(not Actions.is_visible(&"repo.trust_folder"), "Trust this folder leaves the palette")
	expect(await wait_until(func() -> bool: return not _status_text(home, repo).contains("Not trusted")),
			"Home's row is read again")
	var global: String = FileAccess.get_file_as_string(OS.get_environment("GIT_CONFIG_GLOBAL"))
	expect(global.contains("[safe]") and global.contains("untrusted repo"), "the folder is in safe.directory")


## The texts of the labels in `repo`'s Home row status.
func _status_text(home: Home, repo: String) -> String:
	var row: Control = home.row_for(repo)
	if row == null:
		return ""
	var status: Node = row.find_child("Status", true, false)
	if status == null:
		return ""
	var texts: PackedStringArray = []
	for child: Node in status.get_children():
		if child is Label:
			texts.append((child as Label).text)
	return " ".join(texts)


func _row_button(home: Home, repo: String, text: String) -> Button:
	var row: Control = home.row_for(repo)
	if row == null:
		return null
	for node: Node in row.find_children("*", "Button", true, false):
		if (node as Button).text == text:
			return node as Button
	return null
