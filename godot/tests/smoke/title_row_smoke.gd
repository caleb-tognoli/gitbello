extends SmokeTest
## The title row (wiring): on Windows the menus share a row with the window
## buttons, Close reaches Main's quit question, and Settings → Interface →
## Use the system title bar moves the menus back to a row of their own at
## once. A test's window is not the app's own: its frame stays as it is.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	TitleRow.platform_override = "Windows"
	Core.set_settings({"system_title_bar": false})
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	await get_tree().process_frame
	var row: TitleRow = main.title_row()
	expect(row.is_title_row(), "on Windows the menus share the title row")
	expect(main.menu_bar().get_parent() == row, "the menu bar is in the title row")
	expect_eq(String((row.get_parent() as Control).theme_type_variation), "TitleStrip", "the strip is styled as a title row")
	for button_name: String in ["Minimize", "Maximize", "Close"]:
		var button: Button = row.window_button(button_name)
		expect(button != null and button.is_visible_in_tree() and button.icon != null, "%s shows" % button_name)
	expect_eq(row.window_button("Maximize").tooltip_text, "Maximize", "a windowed window offers Maximize")
	expect(row.window_button("Close").get_parent().get_index() > row.drag_area().get_index()
			and row.drag_area().get_index() > main.menu_bar().get_index(), "menus, drag area, then the buttons")
	expect(row.close_requested.is_connected(main.request_quit), "Close asks Main to quit")
	expect(not TitleRow.owns_window and not Core.title_frame_active(TitleRow.window_handle(main.get_window())),
			"a test's window keeps its frame")
	row.set_dimmed(true)
	expect(main.menu_bar().modulate.a < 1.0 and (row.window_button("Close").get_parent() as CanvasItem).modulate.a < 1.0,
			"an unfocused app dims the menus and buttons")
	row.set_dimmed(false)
	expect_eq(main.menu_bar().modulate.a, 1.0, "focus back, they are drawn as before")

	expect(Actions.run_action(&"app.settings"), "Settings opens")
	var settings: SettingsWindow = main.settings_window()
	expect(await wait_until(func() -> bool: return settings.visible), "the settings window shows")
	settings.show_category("Interface")
	var system: CheckBox = settings.get_control(&"system_title_bar") as CheckBox
	expect(system != null and system.is_visible_in_tree() and not system.button_pressed,
			"Interface offers the system title bar, off")
	system.button_pressed = true
	expect(bool(Core.settings()["system_title_bar"]), "the switch saves")
	expect(not row.is_title_row(), "the window buttons go at once")
	expect_eq(String((row.get_parent() as Control).theme_type_variation), "MenuStrip", "the menus get their own row back")
	system.button_pressed = false
	expect(row.is_title_row(), "turned off, the title row comes back")
	settings.hide()

	TitleRow.platform_override = "Linux"
	row.refresh()
	expect(not row.is_title_row(), "elsewhere the menus keep their own row")
	main.queue_free()
	await get_tree().process_frame
	TitleRow.platform_override = ""

	# Another platform's Settings has no such row.
	var linux_main: Main = MAIN.instantiate() as Main
	TitleRow.platform_override = "Linux"
	add_child(linux_main)
	await get_tree().process_frame
	if OS.get_name() != "Windows":
		expect(linux_main.settings_window().get_control(&"system_title_bar") == null,
				"the switch shows only on Windows")
	linux_main.queue_free()
	await get_tree().process_frame
	TitleRow.platform_override = ""
