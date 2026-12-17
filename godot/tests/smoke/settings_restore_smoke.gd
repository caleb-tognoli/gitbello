extends SmokeTest
## The runner's settings restore (smoke_runner.gd, `Core.restore_settings`):
## a setting, a repository's UI state and a shortcut a test changed are put
## back as the run began, so the next test never sees them.


func run() -> void:
	var all_files: bool = Core.changes_all_files()
	var shortcut: String = Actions.shortcut_text(&"app.settings")
	var repo: String = OS.get_temp_dir().path_join("gitbello settings restore")
	var width: Variant = Core.repo_ui_state(repo).get("history_width")

	Core.set_changes_all_files(not all_files)
	expect_eq(Core.set_repo_ui_state(repo, "history_width", 321), "", "a width saved")
	Actions.set_shortcut(&"app.settings", "Ctrl+Alt+F12")
	expect(Core.restore_settings(), "something to put back")
	Actions.reload_shortcuts()
	expect_eq(Core.changes_all_files(), all_files, "All files mode as before")
	expect_eq(Core.repo_ui_state(repo).get("history_width"), width, "the width as before")
	expect_eq(Actions.shortcut_text(&"app.settings"), shortcut, "the shortcut as before")
	expect(not Core.restore_settings(), "then nothing to put back")
	await get_tree().process_frame
