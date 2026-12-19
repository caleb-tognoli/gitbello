extends SmokeTest
## The categorized Settings window: navigation, search, immediate edits,
## validation, reverting and resetting, and live interface colours.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var before: Dictionary = Core.settings()
	var before_theme: String = Core.theme_choice()
	Core.set_settings({"auto_fetch_minutes": 10, "auto_fetch_on_metered": false, "branch_prefix": "", "accent": "", "added_color": "",
		"removed_color": "", "language": "en"})
	L10n.apply("en")
	Core.set_theme_choice("system")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	expect(Actions.run_action(&"app.settings"), "Settings opens")
	var settings: SettingsWindow = main.settings_window()
	expect(await wait_until(func() -> bool: return settings.visible), "the settings window shows")

	expect(settings.get_control(&"pull_mode").is_visible_in_tree(), "General is selected first")
	expect(not settings.get_control(&"accent").is_visible_in_tree(), "other categories are hidden")
	settings.show_category("Interface")
	expect(settings.get_control(&"accent").is_visible_in_tree(), "Interface controls show")
	settings.search.set_text("branch prefix")
	expect(settings.get_control(&"branch_prefix").is_visible_in_tree(), "search finds another category")
	expect(not settings.get_control(&"accent").is_visible_in_tree(), "search hides non-matches")
	settings.show_category("General")

	var minutes: SpinBox = settings.get_control(&"auto_fetch_minutes") as SpinBox
	expect(not settings.get_revert_button(&"auto_fetch_minutes").visible, "the default has no revert button")
	minutes.value = 15
	expect_eq(int(Core.settings()["auto_fetch_minutes"]), 15, "the interval saves immediately")
	expect(settings.get_revert_button(&"auto_fetch_minutes").visible, "a changed value can be reverted")
	settings.get_revert_button(&"auto_fetch_minutes").pressed.emit()
	expect_eq(int(Core.settings()["auto_fetch_minutes"]), 10, "revert restores the interval")
	expect_eq(minutes.value, 10.0, "the control follows the reverted value")

	var metered: CheckBox = settings.get_control(&"auto_fetch_on_metered") as CheckBox
	expect(metered != null and not metered.button_pressed, "auto-fetch on metered connections starts off")
	expect(not settings.get_revert_button(&"auto_fetch_on_metered").visible, "off is the default")
	metered.button_pressed = true
	expect_eq(bool(Core.settings()["auto_fetch_on_metered"]), true, "the switch saves immediately")
	settings.get_revert_button(&"auto_fetch_on_metered").pressed.emit()
	expect_eq(bool(Core.settings()["auto_fetch_on_metered"]), false, "revert turns it off")
	expect(not Core.auto_fetch_paused(), "auto-fetch is not paused without a metered answer")

	settings.show_category("Worktrees")
	var prefix: LineEdit = settings.get_control(&"branch_prefix") as LineEdit
	prefix.text = "bad prefix"
	prefix.text_submitted.emit(prefix.text)
	expect_eq(String(Core.settings()["branch_prefix"]), "", "an invalid prefix is not saved")
	expect(settings._error.visible, "validation is shown inline")
	prefix.text = "caleb/"
	prefix.text_submitted.emit(prefix.text)
	expect_eq(String(Core.settings()["branch_prefix"]), "caleb/", "a valid prefix saves")

	settings.show_category("Interface")
	var language: OptionButton = settings.get_control(&"language") as OptionButton
	language.select(2)
	language.item_selected.emit(2)
	expect_eq(String(Core.settings()["language"]), "it", "the language choice saves")
	expect_eq(TranslationServer.get_locale(), "it", "the language applies immediately")
	settings.get_revert_button(&"language").pressed.emit()
	expect_eq(String(Core.settings()["language"]), "system", "revert restores the System language")
	var theme: OptionButton = settings.get_control(&"theme") as OptionButton
	theme.select(2)
	theme.item_selected.emit(2)
	expect_eq(Core.theme_choice(), "light", "the theme choice saves")
	expect(ThemeManager.light, "the theme applies immediately")
	var accent: ColorPickerButton = settings.get_control(&"accent") as ColorPickerButton
	accent.color = Color("e0569a")
	accent.color_changed.emit(accent.color)
	expect_eq(String(Core.settings()["accent"]), "#e0569a", "the accent saves")
	expect(ThemeManager.accent.is_equal_approx(Color("e0569a")), "the accent applies immediately")
	settings.get_revert_button(&"accent").pressed.emit()
	expect_eq(String(Core.settings()["accent"]), "", "the default accent is restored")

	# Added and removed colours: one colour in both themes, back to each
	# theme's own on revert.
	var project: Theme = ThemeDB.get_project_theme()
	var own_added: Color = project.get_color(&"added_mark", &"DiffView")
	var added: ColorPickerButton = settings.get_control(&"added_color") as ColorPickerButton
	expect(added.color.is_equal_approx(own_added), "the added picker shows the theme's colour")
	added.color = Color("2bb5a0")
	added.color_changed.emit(added.color)
	expect_eq(String(Core.settings()["added_color"]), "#2bb5a0", "the added colour saves")
	expect(project.get_color(&"added_mark", &"DiffView").is_equal_approx(Color("2bb5a0")),
			"diffs use it at once")
	expect(project.get_color(&"added_mark", &"DiffMinimap").is_equal_approx(Color("2bb5a0")),
			"and so does the minimap")
	var removed: ColorPickerButton = settings.get_control(&"removed_color") as ColorPickerButton
	removed.color = Color("d2691e")
	removed.color_changed.emit(removed.color)
	expect_eq(String(Core.settings()["removed_color"]), "#d2691e", "the removed colour saves")
	theme.select(1)
	theme.item_selected.emit(1)
	expect(project.get_color(&"added_mark", &"DiffView").is_equal_approx(Color("2bb5a0")),
			"the dark theme keeps the chosen colour")
	expect(project.get_color(&"removed_mark", &"DiffView").is_equal_approx(Color("d2691e")),
			"and the removed one")
	settings.get_revert_button(&"added_color").pressed.emit()
	expect_eq(String(Core.settings()["added_color"]), "", "revert clears the added colour")
	expect(project.get_color(&"added_mark", &"DiffView").is_equal_approx(AppTheme.palette(false).added),
			"diffs go back to the theme's green")
	theme.select(2)
	theme.item_selected.emit(2)

	# Diff: the count lists as pattern chips; each edit saves at once.
	settings.show_category("Diff")
	expect(settings.get_control(&"code_size").is_visible_in_tree(), "Code size moved to Diff")
	var words: PatternChips = settings.get_control(&"count_words") as PatternChips
	expect(words != null and words.is_visible_in_tree(), "Count words in shows as chips")
	expect_eq(words.pattern_texts(), PackedStringArray(["*.md", "*.markdown", "*.txt", "*.rst", "*.adoc", "*.tex"]),
			"prose files by default")
	expect_eq((settings.get_control(&"count_chars") as PatternChips).chip_count(), 0, "no characters by default")
	words.start_pattern()
	words.pattern_field().text = "docs/"
	words.pattern_field().text_submitted.emit("docs/")
	expect(PackedStringArray(Core.settings()["count_words"]).has("docs/"), "an added pattern saves")
	expect(words.pattern_texts().has("docs/"), "and shows as a chip")
	expect(words.pattern_field().visible, "the field stays open for the next one")
	expect(settings.get_revert_button(&"count_words").visible, "a changed list can be reverted")
	words.remove_button(0).pressed.emit()
	expect(not PackedStringArray(Core.settings()["count_words"]).has("*.md"), "× removes a pattern")
	settings.get_revert_button(&"count_words").pressed.emit()
	expect_eq(PackedStringArray(Core.settings()["count_words"]).size(), 6, "revert restores the prose list")
	expect_eq(words.chip_count(), 6, "and its chips")

	minutes.value = 20
	settings.custom_action.emit(&"reset")
	expect(settings._reset.visible, "Reset All asks for confirmation")
	settings._reset.confirmed.emit()
	expect_eq(int(Core.settings()["auto_fetch_minutes"]), 10, "Reset All restores settings")
	expect_eq(Core.theme_choice(), "system", "Reset All restores the theme")
	expect_eq(String(Core.settings()["language"]), "system", "Reset All restores the language")
	settings._reset.hide()
	settings.hide()

	Core.set_settings(before)
	Core.set_theme_choice(before_theme)
	L10n.apply(String(before.get("language", "system")))
	main.queue_free()
	await get_tree().process_frame
