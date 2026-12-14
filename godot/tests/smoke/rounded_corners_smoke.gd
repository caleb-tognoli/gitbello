extends SmokeTest
## Rounded corners: `AppTheme.inner_box` follows its outer box's rounding and
## stays round when narrow, the theme's progress fills are built with it,
## popup windows are made see-through (their rounded panels' corners show the
## screen behind, not black) while other windows are left alone, the project
## allows per-pixel transparency, and an indeterminate progress bar's sweep is
## drawn by its `ProgressSweep` (never a sliver narrower than its rounding). The screens themselves are checked
## by the corner survey (`tests/visual/corner_survey.gd`).


func run() -> void:
	var outer: StyleBoxFlat = StyleBoxFlat.new()
	outer.set_corner_radius_all(8)
	outer.corner_radius_bottom_left = 2
	outer.set_border_width_all(1)
	var inner: StyleBoxFlat = AppTheme.inner_box(outer, Color.RED, 2)
	expect_eq([inner.corner_radius_top_left, inner.corner_radius_top_right, inner.corner_radius_bottom_right,
			inner.corner_radius_bottom_left], [5, 5, 5, 0], "an inner box's corners: the outer's less the inset and border")
	expect_eq([inner.content_margin_left, inner.content_margin_right], [5.0, 5.0],
			"its sides keep it as wide as its corners")
	expect(not AppTheme.inner_box(outer, Color.TRANSPARENT).draw_center,
			"a transparent inner box draws nothing and lets the parent paint")

	var theme: Theme = AppTheme.build(false)
	for type: StringName in [&"ProgressBar", &"ToastProgress", &"ToastCountdown"]:
		var fill: StyleBoxFlat = theme.get_stylebox(&"fill", type) as StyleBoxFlat
		var track: StyleBoxFlat = theme.get_stylebox(&"background", type) as StyleBoxFlat
		expect(fill.corner_radius_top_left == track.corner_radius_top_left
				and fill.get_minimum_size().x >= fill.corner_radius_top_left * 2,
				"%s's fill follows its track's rounding and never squares when short" % type)

	expect(ProjectSettings.get_setting("display/window/per_pixel_transparency/allowed", false),
			"the project allows see-through windows")
	ThemeManager.install_rounded_corners(get_tree())
	var menu: PopupMenu = PopupMenu.new()
	var panel: PopupPanel = PopupPanel.new()
	var window: Window = Window.new()
	window.visible = false
	add_child(menu)
	add_child(panel)
	add_child(window)
	expect(menu.transparent and panel.transparent, "a popup added after the hook is see-through")
	expect(not window.transparent, "a window that is not a popup is left opaque")
	menu.queue_free()
	panel.queue_free()
	window.queue_free()

	expect_eq(ProgressSweep.span(0.0, 200.0, 6.0, 6.0), Vector2(0.0, 6.0),
			"the sweep enters as a dot against the bar's start, not a sliver")
	expect_eq(ProgressSweep.span(0.5, 200.0, 6.0, 6.0), Vector2(38.0, 50.0),
			"then crosses the bar a chunk of twice its thickness at a time")
	expect_eq(ProgressSweep.span(2.08, 200.0, 6.0, 6.0), Vector2(194.0, 200.0),
			"and leaves as a dot against its end")
	var bar: ProgressBar = ProgressBar.new()
	bar.custom_minimum_size = Vector2(200, 6)
	bar.indeterminate = true
	add_child(bar)
	await get_tree().process_frame
	await get_tree().process_frame
	await get_tree().process_frame
	var sweep: ProgressSweep = bar.get_node_or_null(^"ProgressSweep") as ProgressSweep
	expect(sweep != null, "a progress bar added after the hook gets a sweep")
	expect(bar.get_theme_stylebox(&"fill") is StyleBoxEmpty, "an indeterminate bar's own chunk is hidden")
	bar.indeterminate = false
	bar.value = 40
	await get_tree().process_frame
	await get_tree().process_frame
	await get_tree().process_frame
	expect(bar.get_theme_stylebox(&"fill") is StyleBoxFlat, "and its fill is back once it shows a value")
	bar.queue_free()
	# A bar freed before its sweep joins it: the sweep frees itself (the
	# runner fails on the error a locked free prints, and on a leak at exit).
	var brief: ProgressBar = ProgressBar.new()
	add_child(brief)
	brief.free()
	await get_tree().process_frame
	await get_tree().process_frame
