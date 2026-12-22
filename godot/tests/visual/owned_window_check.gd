extends Node
## Checks that a window that does not block the main one gets it as its owner
## on Windows (`OwnedWindow`), so Windows keeps it above: a plain window shown
## has no owner, `keep_above` sets it, and again after the window was hidden
## and shown (its native window is a new one). Takes no pictures; prints each
## step and exits 1 on a wrong one. Launch windowed: the windows stay off the
## screen and never take the focus.

const FAR: Vector2i = Vector2i(-10000, -10000)

var _failed: bool = false


func _ready() -> void:
	DisplayServer.window_set_position(FAR)
	get_viewport().gui_embed_subwindows = false
	var root: int = TitleRow.window_handle(get_tree().root)
	var window: Window = Window.new()
	window.visible = false
	window.exclusive = false
	window.unfocusable = true
	window.initial_position = Window.WINDOW_INITIAL_POSITION_ABSOLUTE
	window.position = FAR
	window.size = Vector2i(200, 100)
	add_child(window)
	for step: String in ["shown", "shown again"]:
		# `show`, not `popup`: a popup is moved back onto the screen.
		window.show()
		await get_tree().process_frame
		_check(step + ", without an owner", Core.window_owner(TitleRow.window_handle(window)), 0)
		OwnedWindow.keep_above(window)
		_check(step + ", kept above", Core.window_owner(TitleRow.window_handle(window)), root)
		for i: int in 5:
			await get_tree().process_frame
		_check(step + ", frames later", Core.window_owner(TitleRow.window_handle(window)), root)
		window.hide()
		await get_tree().process_frame
	window.queue_free()
	await get_tree().process_frame
	get_tree().quit(1 if _failed else 0)


func _check(step: String, owner_handle: int, expected: int) -> void:
	var right: bool = owner_handle == expected
	_failed = _failed or not right
	print("%s %s: owner %d, expected %d" % ["OK  " if right else "BAD ", step, owner_handle, expected])
