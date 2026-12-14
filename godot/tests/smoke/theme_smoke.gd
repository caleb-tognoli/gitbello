extends SmokeTest
## AppTheme: readable text in both themes with any accent, icons recoloured
## for the light theme, and the accent setting saved and applied.

## Odd accents on top of the presets: very light, very dark, saturated.
const EXTRA_ACCENTS: Array[Color] = [Color.WHITE, Color.BLACK, Color("ffee00"), Color("00ff00")]


func run() -> void:
	var accents: Array[Color] = AppTheme.ACCENT_PRESETS + EXTRA_ACCENTS
	for light: bool in [false, true]:
		var theme_name: String = "light" if light else "dark"
		for accent: Color in accents:
			var accented: AppTheme.Palette = AppTheme.palette(light, accent)
			for background: Color in [accented.selected, accented.selected_focus, accented.selected.blend(accented.hovered),
					accented.selected_focus.blend(accented.hovered)]:
				_expect_readable(accented.selected_text, background,
						"%s, accent %s: selected-row text" % [theme_name, accent.to_html(false)])
		var p: AppTheme.Palette = AppTheme.palette(light)
		# Selected rows stay faint enough that muted text and accent icons
		# (History's outgoing arrow) still show on them. The light theme's
		# accent is pale on any background, so it is held to its plain contrast.
		for background: Color in [p.selected, p.selected_focus]:
			expect(AppTheme.contrast_ratio(p.text_muted, background) >= 3.0,
					"%s: muted text shows on selected rows" % theme_name)
			var accent_min: float = 0.75 * AppTheme.contrast_ratio(p.accent, p.background) if light else 3.0
			expect(AppTheme.contrast_ratio(p.accent, background) >= accent_min,
					"%s: accent icons show on selected rows" % theme_name)
		for background: Color in [p.background, p.surface, p.raised, p.hover]:
			_expect_readable(p.text, background, "%s: text" % theme_name)
		for background: Color in [p.background, p.surface, p.raised]:
			_expect_readable(p.text_muted, background, "%s: muted text" % theme_name)
		var theme: Theme = AppTheme.build(light)
		var discard: Button = Button.new()
		discard.theme = theme
		discard.theme_type_variation = &"ShelfDiscardButton"
		var padding: Vector2 = discard.get_theme_stylebox(&"normal").get_minimum_size()
		for state: StringName in [&"hover", &"pressed", &"hover_pressed"]:
			expect_eq(discard.get_theme_stylebox(state).get_minimum_size(), padding,
					"%s: Discard padding stays stable in %s" % [theme_name, state])
		discard.free()
		# Filter field buttons: squares as tall as the field's row; the small
		# icon buttons outside fields keep their padding in every state.
		for entry: Array in [[&"FilterFieldButton", Vector2(14, 14)], [&"FilterFieldOptions", Vector2(14, 14)],
				[&"SmallIconButton", Vector2(10, 6)]]:
			for state: StringName in [&"normal", &"hover", &"pressed", &"hover_pressed"]:
				expect_eq(_stylebox(theme, entry[0], state).get_minimum_size(), entry[1],
						"%s: %s padding in %s" % [theme_name, entry[0], state])
		var on_badge: StyleBoxFlat = theme.get_stylebox(&"normal", &"CountBadgeAccent") as StyleBoxFlat
		expect_eq(on_badge.bg_color, p.accent, "%s: the on badge fills in the accent" % theme_name)
		_expect_readable(theme.get_color(&"font_color", &"CountBadgeAccent"), p.accent,
				"%s: the on badge's count" % theme_name)
		# The tab bar's overflow arrows: chevrons, a box when hovered.
		for arrow: StringName in [&"increment", &"decrement"]:
			var plain: Texture2D = theme.get_icon(arrow, &"TabBar")
			var hovered: Texture2D = theme.get_icon(StringName("%s_highlight" % arrow), &"TabBar")
			expect(plain is DPITexture and hovered is DPITexture and plain != hovered,
					"%s: TabBar %s is the app's chevron, another when hovered" % [theme_name, arrow])
			expect_eq(plain.get_size(), Vector2(AppTheme.TAB_ARROW_SIZE, AppTheme.TAB_ARROW_SIZE),
					"%s: TabBar %s's size" % [theme_name, arrow])
			expect_eq(hovered.get_size(), plain.get_size(), "%s: hovering keeps %s's size" % [theme_name, arrow])
		var label_text: Color = theme.get_color(&"text_color", &"RefChip")
		for label: StringName in [&"chip_head", &"chip_branch", &"chip_remote", &"chip_tag"]:
			var box: StyleBoxFlat = theme.get_stylebox(label, &"RefChip") as StyleBoxFlat
			_expect_readable(label_text, box.bg_color, "%s: ref chip %s" % [theme_name, label])
		var close: DPITexture = AppTheme.CLOSE as DPITexture
		expect(close != null, "icons are DPITextures")
		if close != null:
			expect_eq(close.color_map.is_empty(), not light, "%s: icons recoloured" % theme_name)
		for icon: StringName in [&"GitBranch", &"GitPush", &"GitPull", &"GitFetch", &"GitWorktree",
				&"GitShelf", &"GitTag", &"Terminal"]:
			expect(AppTheme.icon(icon) is DPITexture, "icon %s loads" % icon)
	AppTheme.build(false)

	# The accent setting: saved through core, normalised, and empty for the default.
	var before: String = String(Core.settings()["accent"])
	expect_eq(Core.set_settings({"accent": "#E0569A"}), "", "accent saved")
	expect_eq(String(Core.settings()["accent"]), "#e0569a", "accent normalised")
	expect(ThemeManager.configured_accent().is_equal_approx(Color("e0569a")), "accent read back")
	expect(not Core.set_settings({"accent": "pink"}).is_empty(), "a bad accent is refused")
	expect_eq(Core.set_settings({"accent": before}), "", "accent restored")
	await get_tree().process_frame


## Stylebox `state` of `type`, or of the type it is a variation of.
func _stylebox(theme: Theme, type: StringName, state: StringName) -> StyleBox:
	var current: StringName = type
	while current != &"" and not theme.has_stylebox(state, current):
		current = theme.get_type_variation_base(current)
	return theme.get_stylebox(state, current)


func _expect_readable(text: Color, background: Color, what: String) -> void:
	var ratio: float = AppTheme.contrast_ratio(text, background)
	expect(ratio >= AppTheme.MIN_CONTRAST, "%s contrast %.2f < %.1f" % [what, ratio, AppTheme.MIN_CONTRAST])
