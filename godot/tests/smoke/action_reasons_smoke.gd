extends SmokeTest
## Every action that can be greyed says why (the palette's hint, a menu
## item's and a button's tooltip): it has a reason, and the reason is not
## empty while it is greyed, with no repository open and with one open
## (fixture `repo-1`, when `cargo xtask smoke` passes `--fixtures`).

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	# The guard itself: a planted action without a reason is caught.
	var planted: ActionRegistry.Action = Actions.register(&"test.reason_probe", "Reasonprobe", "Tests",
			func() -> void: pass, PackedStringArray(), func() -> bool: return false)
	planted.hidden = true
	expect_eq(_without_reason([planted]), PackedStringArray(["test.reason_probe"]),
			"an action with an enabled check and no reason is reported")
	expect_eq(_empty_reasons([planted]), PackedStringArray(["test.reason_probe"]),
			"a greyed action without a reason is reported")

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var actions: Array[ActionRegistry.Action] = _app_actions()
	expect(actions.size() > 150, "the app registers its actions (%d)" % actions.size())
	expect_eq(_without_reason(actions), PackedStringArray(),
			"every action with an enabled check has a reason")
	expect_eq(_empty_reasons(actions), PackedStringArray(),
			"every greyed action says why with no repository open")
	expect_eq(Actions.disabled_reason(&"sync.cancel"), tr("No repository"), "no repository comes first")

	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("action_reasons_smoke: no --fixtures, repository checks skipped")
		main.queue_free()
		return
	main.open_repo(fixtures.path_join("repo-1"))
	var loaded: bool = await wait_until(func() -> bool:
		return main.current_page() != null and main.current_page().session.is_ready() \
				and not main.current_page().session.main_worktree().is_empty())
	expect(loaded, "repo-1 loads")
	if loaded:
		for view: WorktreeView.View in [WorktreeView.View.CHANGES, WorktreeView.View.HISTORY]:
			main.current_page().show_view(view)
			await get_tree().process_frame
			expect_eq(_empty_reasons(actions), PackedStringArray(),
					"every greyed action says why in view %d of repo-1" % view)
		expect_eq(Actions.disabled_reason(&"shelf.filter_branches"), tr("Switch to Shelves"),
				"a view's action names the view to switch to")
		expect_eq(Actions.disabled_reason(&"operation.skip"), tr("No rebase in progress"),
				"Skip says there is no rebase")
		expect_eq(Actions.disabled_reason(&"tag.delete"), tr("Select a tag"), "a tag action asks for a tag")
		expect_eq(Actions.disabled_reason(&"branch.checkout"), tr("Select a branch"),
				"Check out without a branch asks for one instead of saying it is checked out")
	# Close the tabs first: that closes their sessions in Core, which would
	# otherwise hand the next test repo-1's session still under this Main.
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## The app's actions: every registered one but the tests' probes.
func _app_actions() -> Array[ActionRegistry.Action]:
	var out: Array[ActionRegistry.Action] = []
	for action: ActionRegistry.Action in Actions._actions.values():
		if not String(action.id).begins_with("test."):
			out.append(action)
	return out


## Ids of `actions` that have an enabled check but no reason.
func _without_reason(actions: Array[ActionRegistry.Action]) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for action: ActionRegistry.Action in actions:
		if action.enabled.is_valid() and not action.reason.is_valid():
			out.append(String(action.id))
	return out


## Ids of `actions` greyed now whose reason is empty.
func _empty_reasons(actions: Array[ActionRegistry.Action]) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for action: ActionRegistry.Action in actions:
		if not action.is_enabled() and action.disabled_reason().strip_edges().is_empty():
			out.append(String(action.id))
	return out
