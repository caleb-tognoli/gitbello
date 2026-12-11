extends SmokeTest
## The code size and the interface size. Settings → Interface's rows match
## core's limits; Ctrl+wheel over the Changes diff steps the code size (rows,
## characters and the Markdown preview's code follow, it saves, the open
## Settings row follows) and stops at the ends; the zoom actions are greyed
## with no diff shown and step and reset the code size over a text diff; the
## interface size applies live (the window's scale, an open popup closed) and
## an older saved size snaps to an offered one. Fixture `repo-22` (read-only).
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("code_size_smoke: no --fixtures, skipped")
		return
	var limits: Dictionary = Core.size_limits()
	var default_size: int = int(limits["code_default"])
	expect_eq(default_size, AppTheme.DEFAULT_CODE_SIZE, "the theme's default code size is core's")
	expect_eq(Core.set_settings({"code_size": default_size, "interface_size": 100}), "", "the sizes save")
	expect(not Core.set_settings({"code_size": int(limits["code_max"]) + 1}).is_empty(), "a code size past the range is refused")
	expect(not Core.set_settings({"interface_size": 120}).is_empty(), "an interface size not offered is refused")
	for category: Array in SettingsWindow.CATEGORIES:
		for row: Array in category[1]:
			if row[0] == &"code_size":
				expect_eq([row[3][0], row[3][1]], [int(limits["code_min"]), int(limits["code_max"])], "the Code size row's range is core's")
			elif row[0] == &"interface_size":
				expect_eq(PackedInt32Array(row[4]), limits["interface_sizes"] as PackedInt32Array, "the Interface size row offers core's sizes")

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var window: Window = get_window()
	# A larger interface grows the window: later tests in the shard expect
	# the size they had.
	var window_size: Vector2i = window.size
	var screen: float = ThemeManager.screen_scale(window)
	expect(is_equal_approx(window.content_scale_factor, screen), "100% is the screen's own scale")
	var page: RepoTab = main.open_repo(fixtures.path_join("repo-22"))
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.change_count() >= 1), "the fixture has changes")
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	var diff: DiffView = view.diff_view()
	view.list().grab_focus()
	await get_tree().process_frame
	expect(not Actions.is_enabled(&"view.zoom_in"), "Zoom in is greyed with no file shown")
	expect_eq(Actions.disabled_reason(&"view.zoom_in"), "Select a file", "its reason")

	var list: ChangeList = view.list()
	for i: int in list.row_count():
		if list.path_at(i) == "app.txt":
			list.select_only(i)
	expect(await wait_until(func() -> bool: return diff.row_count() > 0 and diff.is_visible_in_tree()), "app.txt's diff loads")
	expect_eq(diff.row_height(), 20.0, "rows are 20 px at the default size")
	var narrow: float = diff._char_width
	# What a Ctrl+wheel notch costs next to a whole theme rebuild (printed).
	var started: int = Time.get_ticks_usec()
	ThemeManager.step_code_size(main, 1)
	var stepped: int = Time.get_ticks_usec()
	ThemeManager.apply(main)
	var rebuilt: int = Time.get_ticks_usec()
	ThemeManager.step_code_size(main, -1)
	print("code_size_smoke: a size step %d us, a theme rebuild %d us" % [stepped - started, rebuilt - stepped])

	_wheel(diff, MOUSE_BUTTON_WHEEL_UP)
	expect_eq(int(Core.settings()["code_size"]), default_size + 1, "Ctrl+wheel up saves a larger code size")
	expect_eq(diff.get_theme_font_size(&"font_size", DiffView.DIFF_THEME_TYPE), default_size + 1, "the diff's text grows")
	expect(diff.row_height() > 20.0, "its rows grow with it")
	expect(diff._char_width > narrow, "its characters are measured again (the caret's columns)")
	expect_eq(main.get_theme_font_size(&"code_font_size", &"MarkdownDiff"), default_size + 1, "the Markdown preview's code follows")
	_wheel(diff, MOUSE_BUTTON_WHEEL_DOWN)
	_wheel(diff, MOUSE_BUTTON_WHEEL_DOWN)
	expect_eq(int(Core.settings()["code_size"]), default_size - 1, "Ctrl+wheel down makes it smaller")
	for i: int in 30:
		_wheel(diff, MOUSE_BUTTON_WHEEL_DOWN)
	expect_eq(int(Core.settings()["code_size"]), int(limits["code_min"]), "it stops at the smallest size")
	var scrolled: float = diff.scroll_offset()
	var plain: InputEventMouseButton = InputEventMouseButton.new()
	plain.button_index = MOUSE_BUTTON_WHEEL_DOWN
	plain.pressed = true
	diff._gui_input(plain)
	expect_eq(int(Core.settings()["code_size"]), int(limits["code_min"]), "the wheel alone does not size the code")
	expect(diff.scroll_offset() >= scrolled, "the wheel alone still scrolls")

	diff.grab_focus()
	await get_tree().process_frame
	expect(Actions.is_enabled(&"view.zoom_in"), "Zoom in runs on a text diff")
	expect(Actions.run_action(&"view.zoom_in"), "Zoom in runs")
	expect_eq(ThemeManager.code_size, int(limits["code_min"]) + 1, "Zoom in steps the code size")
	expect(Actions.run_action(&"view.zoom_reset"), "Reset zoom runs")
	expect_eq(int(Core.settings()["code_size"]), default_size, "Reset zoom brings back the default")
	expect_eq(diff.row_height(), 20.0, "and the default rows")

	# Settings: the Code size row follows Ctrl+wheel; the Interface size
	# applies live.
	expect(Actions.run_action(&"app.settings"), "Settings opens")
	var settings: SettingsWindow = main.settings_window()
	expect(await wait_until(func() -> bool: return settings.visible), "the settings window shows")
	settings.show_category("Interface")
	var code: SpinBox = settings.get_control(&"code_size") as SpinBox
	expect_eq(code.value, float(default_size), "the Code size row shows the size")
	_wheel(diff, MOUSE_BUTTON_WHEEL_UP)
	expect_eq(code.value, float(default_size + 1), "the open row follows Ctrl+wheel")
	expect(settings.get_revert_button(&"code_size").visible, "a changed size can be reverted")
	settings.get_revert_button(&"code_size").pressed.emit()
	expect_eq(ThemeManager.code_size, default_size, "revert applies the default size")
	code.value = 16
	expect_eq(ThemeManager.code_size, 16, "the row applies the size")
	settings.get_revert_button(&"code_size").pressed.emit()

	var popup: PopupMenu = PopupMenu.new()
	popup.add_item("Probe")
	main.add_child(popup)
	popup.popup(Rect2i(Vector2i(40, 40), Vector2i(100, 30)))
	await get_tree().process_frame
	var interface: OptionButton = settings.get_control(&"interface_size") as OptionButton
	var at: int = (limits["interface_sizes"] as PackedInt32Array).find(125)
	interface.select(at)
	interface.item_selected.emit(at)
	expect_eq(int(Core.settings()["interface_size"]), 125, "the interface size saves")
	expect(is_equal_approx(window.content_scale_factor, screen * 1.25), "it applies at once (%s)" % window.content_scale_factor)
	expect(not popup.visible, "a popup open at the old scale closes")
	var least: Vector2i = Vector2i((Vector2(Main.MIN_WINDOW_SIZE) * window.content_scale_factor).ceil())
	var usable: Vector2i = DisplayServer.screen_get_usable_rect(window.current_screen).size
	if usable.x > 0 and usable.y > 0:
		least = least.min(usable)
	expect_eq(window.min_size, least, "the window's minimum size follows the scale")
	expect(not ThemeManager.apply_scale(window), "applying the same scale again changes nothing")
	settings.get_revert_button(&"interface_size").pressed.emit()
	expect(is_equal_approx(window.content_scale_factor, screen), "revert brings back 100%")
	window.size = window_size
	popup.queue_free()
	settings.hide()
	Core.set_settings({"code_size": default_size, "interface_size": 100})
	main.queue_free()
	await get_tree().process_frame


func _wheel(target: Control, button: MouseButton) -> void:
	var wheel: InputEventMouseButton = InputEventMouseButton.new()
	wheel.button_index = button
	wheel.ctrl_pressed = true
	wheel.pressed = true
	target._gui_input(wheel)
