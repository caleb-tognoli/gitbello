extends SmokeTest
## Retry on a failed diff, wired in Changes on fixture `repo-1`: a broken
## global config makes the diff fail inline with Retry (not Load), a hidden
## panel cannot retry, `diff.retry` runs through the registry and shows the
## loading line at once, and Retry recovers the diff once the config is
## fixed; the highlighted path, the filter, the inclusion and the draft
## stay. The panel shows Retry for failures only. History's and Shelves'
## retries and the shots are in `tests/visual/diff_retry_flow.gd`; retry
## and its deduplication are tested in core (`diff_retry`).
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("diff_retry_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-1")
	var config_path: String = fixtures.path_join("global.gitconfig")
	var config: String = read_file(config_path)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.change_count() == 2), "fixture is ready")
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	expect(await wait_until(func() -> bool: return String(session.diff_info().get("state", "")) == "ready"),
			"initial diff loaded")
	changes.filter_field().set_text("app")
	changes.commit_box().set_message("Keep this draft", "And its description")
	session.pick_all(false)
	var picks: int = session.picked_count()
	var panel: DiffPanel = changes.diff_panel()
	var path: String = String(session.diff_info().get("path", ""))

	write_file(config_path, "[invalid-retry-test\n")
	session.clear_diff()
	session.select_change(path, false)
	changes._on_diff_changed()
	expect(await wait_until(func() -> bool: return String(session.diff_info().get("state", "")) == "error"),
			"a real failed read reaches the panel")
	expect(panel.message_text().contains("Cannot show this diff."), "the failure is inline")
	await get_tree().process_frame
	var label: Label = panel.get_node("%DiffMessageLabel") as Label
	expect(label.get_global_rect().end.x <= panel.get_global_rect().end.x, "the error wraps inside the pane")
	var button: Button = panel.get_node("%RetryButton") as Button
	expect(button.is_visible_in_tree(), "Retry is visible")
	expect(not (panel.get_node("%LoadButton") as Button).visible, "Retry is not Load")
	panel.hide()
	expect(not Actions.is_enabled(&"diff.retry"), "a hidden panel cannot retry")
	panel.show()
	expect(Actions.run_action(&"diff.retry"), "Retry runs through the registry")
	expect_eq(String(session.diff_info().get("state", "")), "loading", "the retry starts at once")
	expect(panel.loading_indicator().is_blocking(), "and shows loading at once")
	expect(await wait_until(func() -> bool: return String(session.diff_info().get("state", "")) == "error"),
			"it fails again")
	write_file(config_path, config)
	button.grab_focus()
	press("Enter")
	expect(await wait_until(func() -> bool: return String(session.diff_info().get("state", "")) == "ready"),
			"pressing Retry recovers the diff")
	expect(not Actions.is_enabled(&"diff.retry") and not button.visible, "Retry goes after recovery")
	expect_eq(changes.current_path(), "app.txt", "Changes keeps its highlighted path")
	expect_eq(changes.filter_field().text(), "app", "Changes keeps its filter")
	expect_eq(session.picked_count(), picks, "Retry does not change commit inclusion")
	expect_eq(changes.commit_box().summary(), "Keep this draft", "Retry keeps the draft")
	await _message_states()
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _message_states() -> void:
	var panel: DiffPanel = load("res://ui/diff_view/diff_panel.tscn").instantiate() as DiffPanel
	add_child(panel)
	await get_tree().process_frame
	var retry: Button = panel.get_node("%RetryButton") as Button
	for state: String in ["none", "loading", "ready"]:
		var info: Dictionary = {"state": state, "path": "f.txt", "kind": "head", "line_count": 0, "max_line": 0}
		panel.show_info(info)
		expect(not retry.visible, state + ": no Retry")
	for content: String in ["binary", "empty", "too_large"]:
		panel.show_info({"state": "ready", "path": "f.txt", "kind": "head", "content": content,
				"old_size": 0, "new_size": 1, "bytes": 100})
		expect(not retry.visible, content + ": no Retry")
		expect_eq((panel.get_node("%LoadButton") as Button).visible, content == "too_large",
				content + ": Load remains separate")
	panel.queue_free()
	await get_tree().process_frame
