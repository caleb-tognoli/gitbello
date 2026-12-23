extends SmokeTest
## An error toast's Details window (`ErrorDetails`): the command's chip, the
## output as read-only selectable text that wraps and scrolls, Copy (the
## command and the output, the window stays open), Escape and Close, and Show
## in Git log only for an error an action of the log caused (git_log_smoke
## follows it there).

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var command: String = "fetch origin"
	var stderr: String = "fatal: Cannot read 'space and é/[literal].git'\n\tsecond line\n"
	for index: int in 60:
		stderr += "%03d %s\n" % [index, "long-unbroken-path".repeat(20)]
	Core.git_error.emit("C:/fixture/error-details", {
		"kind": "other", "title": "Fetch failed", "message": "Cannot fetch", "command": command, "stderr": stderr,
	})
	var info: Button = null
	for node: Node in main.toasts().find_children("*", "Button", true, false):
		if (node as Button).tooltip_text == "Details":
			info = node as Button
	expect(info != null, "a git error's toast has Details")
	if info == null:
		main.queue_free()
		return
	var copied: Array[String] = []
	var saved_clipboard: Callable = ErrorDetails.clipboard
	ErrorDetails.clipboard = func(value: String) -> void: copied.append(value)

	info.pressed.emit()
	await get_tree().process_frame
	var details: ErrorDetails = _details(main.toasts())
	var form: FormDialog = details.form()
	expect_eq(form.title, "error-details: Fetch failed", "the window has the toast's title")
	expect(form.question_text().begins_with("git fetch origin"), "the command shows in a chip: %s" % form.question_text())
	var output: TextEdit = details.output()
	expect_eq(output.text, stderr, "whitespace, Unicode and long output remain exact")
	expect(not output.editable and output.is_selecting_enabled(), "the output can be selected, not edited")
	expect(output.has_focus(), "the output has the focus")
	expect(output.get_v_scroll_bar().max_value > output.get_v_scroll_bar().page, "long output scrolls")
	expect(form.size.y <= main.get_viewport_rect().size.y, "the window stays within the app's height")
	expect_eq(form.button_texts(), PackedStringArray(["Close", "Copy"]), "no Show in Git log without an action")
	form.get_ok_button().pressed.emit()
	expect_eq(copied, ["git fetch origin\n\n" + stderr] as Array[String], "Copy takes the command and the output")
	expect(form.visible and form.ok_button_text == "Copied", "and says so, the window still open")

	var target: WeakRef = weakref(details)
	press("Escape", form)
	expect(await wait_until(func() -> bool: return target.get_ref() == null, 1000), "Escape closes and frees the window")
	info.pressed.emit()
	await get_tree().process_frame
	target = weakref(_details(main.toasts()))
	_details(main.toasts()).form().get_cancel_button().pressed.emit()
	expect(await wait_until(func() -> bool: return target.get_ref() == null, 1000), "Close frees it too")
	ErrorDetails.clipboard = saved_clipboard
	main.queue_free()
	await get_tree().process_frame


func _details(toasts: Toasts) -> ErrorDetails:
	for child: Node in toasts.get_children():
		if child is ErrorDetails and not child.is_queued_for_deletion():
			return child as ErrorDetails
	return null
