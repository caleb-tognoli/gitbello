extends SmokeTest
## `ChipFlow`: chips wrap onto lines; without `max_lines` every line shows
## and it never scrolls (a wheel over it reaches the container around it);
## with `max_lines` it is as tall as that many lines, scrolls past them with
## its thin bar only while it overflows, and `reveal` and focus scroll a
## chip into view; it fits every line again once they fit.


func run() -> void:
	ThemeManager.apply(self)
	var box: VBoxContainer = VBoxContainer.new()
	add_child(box)
	box.position = Vector2.ZERO
	box.size = Vector2(1000.0, 10.0)
	var flow: ChipFlow = ChipFlow.new()
	box.add_child(flow)
	for i: int in 12:
		var chip: Button = Button.new()
		chip.text = "chip-%d" % i
		chip.custom_minimum_size.x = 100.0
		flow.content().add_child(chip)
	await _settle()
	var line: float = (flow.content().get_child(0) as Control).size.y
	expect_eq(flow.line_count(), 2, "twelve 100 px chips take two lines in 1000 px")
	expect(not flow.overflows(), "with no cap nothing overflows")
	expect(absf(flow.size.y - flow.content().size.y) < 0.5, "every line shows")
	expect_eq(flow.vertical_scroll_mode, ScrollContainer.SCROLL_MODE_DISABLED, "and it never scrolls")

	box.size.x = 330.0
	await _settle()
	expect_eq(flow.line_count(), 4, "narrower, they wrap onto four lines")
	expect(flow.size.y > line * 4.0, "still every line (%.0f)" % flow.size.y)

	# A wheel over an uncapped flow scrolls the container around it.
	var outer: ScrollContainer = ScrollContainer.new()
	outer.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	outer.position = Vector2(0.0, 400.0)
	outer.size = Vector2(330.0, 60.0)
	add_child(outer)
	box.reparent(outer, false)
	box.position = Vector2.ZERO
	box.custom_minimum_size.x = 320.0
	await _settle()
	var wheel: InputEventMouseButton = InputEventMouseButton.new()
	wheel.button_index = MOUSE_BUTTON_WHEEL_DOWN
	wheel.pressed = true
	wheel.factor = 1.0
	wheel.position = outer.get_global_rect().get_center()
	wheel.global_position = wheel.position
	get_viewport().push_input(wheel)
	await _settle()
	expect(outer.scroll_vertical > 0, "a wheel over an uncapped flow scrolls the container around it")
	box.reparent(self, false)
	box.position = Vector2.ZERO
	box.custom_minimum_size.x = 0.0
	box.size.x = 330.0
	outer.queue_free()

	flow.max_lines = 2
	await _settle()
	expect(flow.overflows(), "four lines overflow a cap of two")
	var separation: float = float(flow.content().get_theme_constant(&"v_separation"))
	expect(absf(flow.size.y - (line * 2.0 + separation)) < 1.0,
			"it is two lines tall (%.0f, a line %.0f)" % [flow.size.y, line])
	expect(flow.get_v_scroll_bar().visible, "the thin bar shows while it overflows")
	expect(flow.get_v_scroll_bar().size.x <= 6.0, "and is thin (%.0f px)" % flow.get_v_scroll_bar().size.x)

	var last: Control = flow.content().get_child(11) as Control
	flow.reveal(last)
	await _settle()
	expect(flow.scroll_vertical > 0, "reveal scrolls a chip on a later line into view")
	expect(_shown(flow, last), "the last chip shows")
	var first: Button = flow.content().get_child(0) as Button
	first.grab_focus()
	await _settle()
	expect(_shown(flow, first), "a focused chip scrolls into view")
	first.release_focus()

	flow.scroll_vertical = 0
	await _settle()
	wheel.position = flow.get_global_rect().get_center()
	wheel.global_position = wheel.position
	get_viewport().push_input(wheel)
	await _settle()
	expect(flow.scroll_vertical > 0, "the wheel scrolls its lines")

	box.size.x = 1000.0
	await _settle()
	expect(not flow.overflows() and not flow.get_v_scroll_bar().visible, "widening fits the lines: no bar")
	expect(absf(flow.size.y - flow.content().size.y) < 0.5, "and every line shows")
	box.queue_free()
	await get_tree().process_frame


func _settle() -> void:
	for frame: int in 4:
		await get_tree().process_frame


## Whether `control` shows whole in `flow`'s scrolled area.
static func _shown(flow: ChipFlow, control: Control) -> bool:
	var view: Rect2 = flow.get_global_rect()
	var rect: Rect2 = control.get_global_rect()
	return rect.position.y >= view.position.y - 1.0 and rect.end.y <= view.end.y + 1.0
