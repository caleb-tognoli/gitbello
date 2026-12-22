extends SmokeTest
## A launch (docs/STARTUP.md): the loading shell's copies of the shell's
## names match the real ones and its saved tabs are the ones that will open;
## saved repository tabs come back as pending tabs, the shown one opens
## first and the others after it, a pending tab chosen, asked for or closed
## early; Settings → Keyboard builds its rows only when shown; the splash
## colour file. Uses the fixture repositories (`-- --fixtures=<dir>`).

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	_check_shell_names()
	_check_shell_spinners()
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("startup_smoke: no --fixtures, skipped")
		return
	var repos: Array[String] = []
	for n: int in range(1, 4):
		repos.append(fixtures.path_join("repo-%d" % n))
	_check_saved_tabs(repos, fixtures)
	_check_splash(fixtures)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	_check_page_names(main)
	_check_lazy_shortcuts(main)
	await _check_restore(main, repos)
	await _check_shown_first(main, repos)
	await _check_early_close_and_open(main, repos)
	main.queue_free()
	await get_tree().process_frame


## The names `Boot` draws before the shell's scripts load.
func _check_shell_names() -> void:
	expect_eq(Boot.MIN_WINDOW_SIZE, Main.MIN_WINDOW_SIZE, "the loading shell's minimum window size is Main's")
	var titles: Array[String] = []
	for entry: Array in AppMenuBar.MENUS:
		titles.append(String(entry[0]))
	expect_eq(Boot.MENU_TITLES, titles, "the loading shell's menu titles are the menu bar's")


## The shell's repository tabs turn their spinners, and hand the frame on.
func _check_shell_spinners() -> void:
	Boot.take_spin_frame()
	var boot: Boot = Boot.new()
	boot._add_tabs({"tabs": [["repo-1", &""], ["Home", &"Home"]], "shown": 0})
	var bar: RepoTabBar = boot._tabs
	expect_eq(bar.get_tab_icon(0), AppTheme.spinner(0, ThemeManager.light), "the shell's repository tab shows the spinner")
	boot._spin()
	expect_eq(bar.get_tab_icon(0), AppTheme.spinner(1, ThemeManager.light), "which turns while the app loads")
	expect_eq(bar.get_tab_icon(1), AppTheme.icon(&"Home"), "an app page keeps its icon")
	expect_eq(Boot.take_spin_frame(), 1, "the window's spinners go on from its frame")
	expect_eq(Boot.take_spin_frame(), 0, "handed on once")
	for node: Node in [boot._menu_bar, bar, boot._line, boot._spinner, boot]:
		node.free()


func _check_page_names(main: Main) -> void:
	for kind: String in Boot.PAGES:
		var page: TabPage = main._kinds.get(StringName(kind), null)
		expect(page != null, "the loading shell's page %s is one of Main's" % kind)
		if page != null:
			expect_eq(Boot.PAGES[kind], [page.title, page.icon], "page %s's title and icon" % kind)


func _check_saved_tabs(repos: Array[String], fixtures: String) -> void:
	var saved: Array[Dictionary] = [{"path": repos[0]}, {"page": "home"}, {"path": fixtures.path_join("gone")},
			{"path": repos[1]}]
	Core.save_tabs(saved, 3)
	var shell: Dictionary = Boot.saved_tabs()
	expect_eq(shell["tabs"], [["repo-1", &""], ["Home", &"Home"], ["repo-2", &""]],
			"the shell shows each tab that will open, a missing folder left out")
	expect_eq(shell["shown"], 2, "and the saved active tab, counted among them")
	var home_alone: Array[Dictionary] = [{"page": "home"}]
	Core.save_tabs(home_alone, 0)
	expect((Boot.saved_tabs()["tabs"] as Array).is_empty(), "Home alone fills the window: no tabs")
	var none: Array[Dictionary] = []
	Core.save_tabs(none, -1)


func _check_splash(fixtures: String) -> void:
	var path: String = fixtures.path_join("startup.cfg")
	var dark: Color = Color(0.1, 0.11, 0.12)
	expect_eq(ThemeManager.save_splash(path, dark), "", "the splash colour is written")
	var file: ConfigFile = ConfigFile.new()
	expect_eq(file.load(path), OK, "as a settings override Godot reads")
	expect_eq(file.get_value("application", "boot_splash/bg_color", Color.BLACK), dark, "the colour")
	file.set_value("smoke", "kept", true)
	file.save(path)
	ThemeManager.save_splash(path, dark)
	var again: ConfigFile = ConfigFile.new()
	again.load(path)
	expect(again.has_section_key("smoke", "kept"), "the same colour is not written again")
	ThemeManager.save_splash(path, Color.WHITE)
	var other: ConfigFile = ConfigFile.new()
	other.load(path)
	expect(not other.has_section_key("smoke", "kept")
			and other.get_value("application", "boot_splash/bg_color", Color.BLACK) == Color.WHITE,
			"another colour replaces it")
	expect(OS.get_environment("GITBELLO_CONFIG") != "", "tests run with a scratch config, so the app writes no splash file")


func _check_lazy_shortcuts(main: Main) -> void:
	var shortcuts: ShortcutsPage = main.settings_window().shortcuts
	expect(shortcuts._rows.is_empty(), "Settings → Keyboard builds no rows while hidden")
	expect(shortcuts.count_matches("commit") > 0, "Settings' search counts its matches without them")
	expect(shortcuts._rows.is_empty(), "still none")
	expect(not shortcuts.row(&"changes.commit").is_empty(), "a row asked for is built then")


func _check_restore(main: Main, repos: Array[String]) -> void:
	var saved: Array[Dictionary] = [{"path": repos[0]}, {"path": repos[1]}, {"path": repos[2]}]
	Core.save_tabs(saved, 1)
	main._restore_tabs()
	var bar: RepoTabBar = main.tab_bar()
	expect_eq(bar.tab_count, 3, "the saved tabs are in the bar at once")
	expect_eq(main.tab_count(), 0, "none opened yet")
	expect(bar.get_tab_metadata(1) is PendingTab and bar.current_tab == 1, "the saved active tab is shown, pending")
	expect_eq([bar.get_tab_title(0), bar.get_tab_title(1), bar.get_tab_title(2)], ["repo-1", "repo-2", "repo-3"],
			"titled by their folders")
	expect_eq(bar.marker_at(1), &"", "with the spinner in the marker's place")
	expect((bar.get_tab_metadata(1) as PendingTab).visible, "the shown pending tab's page shows")
	expect_eq(_saved_paths(repos), repos, "the saved tabs stay as they were")
	expect(await wait_until(func() -> bool: return main.tab_count() >= 1), "a tab opens after the first frame")
	expect_eq(main.page_at(0).title(), "repo-2", "the shown tab first")
	expect(main.current_page() != null and main.current_page().title() == "repo-2", "and it stays shown")
	expect(await wait_until(func() -> bool: return main.tab_count() == 3), "the others follow")
	expect_eq([bar.get_tab_title(0), bar.get_tab_title(1), bar.get_tab_title(2)], ["repo-1", "repo-2", "repo-3"],
			"each in its place")
	expect_eq(bar.current_tab, 1, "the shown tab still shown")
	expect_eq(_saved_paths(repos), repos, "the same tabs saved")
	expect_eq(Core.saved_active_tab(), 1, "and the same one active")
	_close_all(main)


func _check_shown_first(main: Main, repos: Array[String]) -> void:
	var saved: Array[Dictionary] = [{"path": repos[0]}, {"path": repos[1]}, {"path": repos[2]}]
	Core.save_tabs(saved, 0)
	main._restore_tabs()
	main.tab_bar().current_tab = 2
	expect(await wait_until(func() -> bool: return main.tab_count() >= 1), "a tab opens")
	expect_eq(main.page_at(0).title(), "repo-3", "a pending tab chosen before the first frame opens first")
	expect(await wait_until(func() -> bool: return main.tab_count() == 3), "the others follow")
	_close_all(main)


func _check_early_close_and_open(main: Main, repos: Array[String]) -> void:
	var saved: Array[Dictionary] = [{"path": repos[0]}, {"path": repos[1]}, {"path": repos[2]}]
	Core.save_tabs(saved, 0)
	main._restore_tabs()
	var bar: RepoTabBar = main.tab_bar()
	main.close_tab(2)
	expect_eq(bar.tab_count, 2, "a pending tab closes")
	expect_eq(_saved_paths(repos), [repos[0], repos[1]], "and leaves the saved tabs")
	var opened: RepoTab = main.open_repo(repos[1])
	expect(opened != null and opened.title() == "repo-2", "a pending repository asked for opens at once")
	expect_eq(bar.current_tab, main.tab_bar().get_tab_count() - 1, "shown, in its own place")
	expect(await wait_until(func() -> bool: return main.tab_count() == 2), "the other one follows")
	expect_eq(main.tab_count(), 2, "and nothing else")
	_close_all(main)


## The saved tabs' paths, as `repos` spells them where they are the same.
func _saved_paths(repos: Array[String]) -> Array[String]:
	var paths: Array[String] = []
	for entry: Dictionary in Core.saved_tabs():
		var path: String = String(entry.get("path", ""))
		for repo: String in repos:
			if Paths.same(repo, path):
				path = repo
		paths.append(path)
	return paths


func _close_all(main: Main) -> void:
	while main.tab_bar().tab_count > 0:
		main.close_tab(0)
