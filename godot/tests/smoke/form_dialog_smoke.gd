extends SmokeTest
## FormDialog's questions: a subject row without a check box, its facts and
## dim line, and the app's one button order (a second answer apart at the
## left, Cancel then OK on the right) on forms and on plain dialogs.

const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")


func run() -> void:
	var form: FormDialog = FORM.instantiate() as FormDialog
	add_child(form)
	var answers: Array[String] = []
	form.begin("Unsaved edits", "Save", func(_values: Dictionary) -> void: answers.append("ok"))
	form.narrow()
	form.set_ok_icon(AppTheme.icon(&"Save"))
	form.set_alternative("Discard", func() -> void: answers.append("discard"), true)
	form.add_subject(&"FileModified", "app.txt", [{"text": "Unsaved"}], "", "", "src/app.txt", "M")
	form.add_note("A dim line.")
	# Without the app's theme the form has no width of its own.
	form.min_size = Vector2i(420, 0)
	form.open()
	await get_tree().process_frame

	expect_eq(form.question_text(), "app.txt · Unsaved\nA dim line.", "the question lists its subject, facts and line")
	expect(form.find_children("*", "CheckBox", true, false).is_empty(), "a subject has no check box")
	expect_eq(_order(form), PackedStringArray(["Discard", "Cancel", "Save"]), "Discard, then Cancel and Save")
	var discard: Button = form.alternative_button()
	var cancel: Button = form.get_cancel_button()
	var ok: Button = form.get_ok_button()
	expect(discard.get_global_rect().end.x < cancel.get_global_rect().position.x - 40.0,
			"Discard sits apart at the left: %s / %s" % [discard.get_global_rect(), cancel.get_global_rect()])
	expect(cancel.get_global_rect().end.x <= ok.get_global_rect().position.x, "Cancel sits left of OK")
	expect_eq(discard.theme_type_variation, &"DangerButton", "Discard is red")
	expect(ok.icon != null, "OK carries the operation's icon")
	discard.pressed.emit()
	expect_eq(answers, ["discard"] as Array[String], "Discard runs its answer")
	expect(not form.visible, "and closes the question")

	form.begin("Delete branch", "Delete", func(_values: Dictionary) -> void: answers.append("delete"))
	form.make_destructive()
	expect(not form.alternative_button().visible, "begin clears the second answer")
	expect(ok.icon != null and ok.theme_type_variation == &"DangerButton", "a delete's OK is red with the delete icon")
	form.open()
	await get_tree().process_frame
	await get_tree().process_frame
	expect(ok.get_global_rect().end.x > float(form.size.x) - 40.0,
			"without a second answer, OK still ends at the right: %s in %d" % [ok.get_global_rect(), form.size.x])
	expect(form.submit(), "OK submits")
	expect_eq(answers, ["discard", "delete"] as Array[String], "OK runs the question's run")
	form.queue_free()

	# A plain dialog with a custom button takes the same order.
	var plain: ConfirmationDialog = ConfirmationDialog.new()
	plain.ok_button_text = "Initialize"
	plain.add_button("Scan inside", false, &"scan")
	add_child(plain)
	FormDialog.align_right(plain, plain.get_ok_button())
	plain.popup_centered(Vector2i(420, 0))
	await get_tree().process_frame
	expect_eq(_order(plain), PackedStringArray(["Scan inside", "Cancel", "Initialize"]), "a plain dialog too")
	plain.queue_free()
	await get_tree().process_frame


## The visible buttons of `dialog`'s button row, left to right.
func _order(dialog: ConfirmationDialog) -> PackedStringArray:
	var buttons: Array[Button] = []
	for node: Node in dialog.get_cancel_button().get_parent().find_children("*", "Button", true, false):
		var button: Button = node as Button
		if button.is_visible_in_tree() and not button.text.is_empty():
			buttons.append(button)
	buttons.sort_custom(func(a: Button, b: Button) -> bool:
		return a.get_global_rect().position.x < b.get_global_rect().position.x)
	var out: PackedStringArray = PackedStringArray()
	for button: Button in buttons:
		out.append(button.text)
	return out
