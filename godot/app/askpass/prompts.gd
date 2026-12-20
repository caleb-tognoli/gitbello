class_name Prompts
extends Node
## Shows the core's sign-in, passphrase and new-host prompts
## (`Core.prompt_asked`, docs/ASKPASS.md) one at a time in a `PromptDialog`,
## over the gitbello window that has focus (where the run was just
## started), and answers them. The others wait in order. A prompt that
## closes elsewhere (its run stopped) closes its dialog or leaves the queue.

## Asks the OS for attention (flashes the taskbar button); tests replace it.
var request_attention: Callable = func(window: Window) -> void: window.request_attention()

## Prompts waiting for the dialog, oldest first.
var _queue: Array[Dictionary] = []
var _dialog: PromptDialog = null
var _app_focused: bool = true


func _ready() -> void:
	Core.prompt_asked.connect(_on_asked)
	Core.prompt_closed.connect(_on_closed)
	_app_focused = DisplayServer.window_is_focused()
	# Prompts that opened before this window did.
	for prompt: Dictionary in Core.open_prompts():
		_on_asked(prompt)


func _exit_tree() -> void:
	_queue.clear()
	_release(true)


## Frees the dialog once it is closed (or this node goes): it lives in a
## window, not under this node, so it would outlive Main.
func _release(always: bool = false) -> void:
	if _dialog == null or not is_instance_valid(_dialog) or (_dialog.visible and not always):
		return
	var gone: PromptDialog = _dialog
	_dialog = null
	gone.queue_free()


func _notification(what: int) -> void:
	if what == NOTIFICATION_APPLICATION_FOCUS_IN or what == NOTIFICATION_APPLICATION_FOCUS_OUT:
		_app_focused = what == NOTIFICATION_APPLICATION_FOCUS_IN


## The dialog on screen, or null (smoke and visual tests).
func dialog() -> PromptDialog:
	return _dialog if _dialog != null and _dialog.visible else null


## How many prompts wait behind the one shown.
func queued() -> int:
	return _queue.size()


func _on_asked(prompt: Dictionary) -> void:
	var id: int = int(prompt["id"])
	if _shown_id() == id or _queue.any(func(p: Dictionary) -> bool: return int(p["id"]) == id):
		return
	_queue.append(prompt)
	if dialog() == null:
		_show_next()


func _on_closed(id: int) -> void:
	_queue = _queue.filter(func(p: Dictionary) -> bool: return int(p["id"]) != id)
	if _shown_id() == id:
		_dialog.dismiss()
		_show_next()


func _shown_id() -> int:
	return int(_dialog.prompt["id"]) if dialog() != null else -1


func _show_next() -> void:
	if _queue.is_empty():
		_release()
		return
	var prompt: Dictionary = _queue.pop_front()
	var parent: Window = _host_window()
	if _dialog == null or not is_instance_valid(_dialog) or _dialog.get_parent() != parent:
		if _dialog != null and is_instance_valid(_dialog):
			_dialog.queue_free()
		_dialog = (load("res://app/askpass/prompt_dialog.tscn") as PackedScene).instantiate() as PromptDialog
		if _dialog == null:
			return
		_dialog.name = "PromptDialog"
		_dialog.answered.connect(_on_answered)
		_dialog.cancelled.connect(_on_cancelled)
		_dialog.tree_exiting.connect(_on_dialog_gone.bind(_dialog))
		parent.add_child(_dialog)
	_dialog.show_prompt(prompt)
	if not _app_focused:
		request_attention.call(parent)


## The gitbello window with focus (a dialog already open in it has focus
## itself, so the prompt opens above it), else the last dialog left open,
## else the main window.
func _host_window() -> Window:
	var root: Window = get_tree().root
	var windows: Array[Node] = root.find_children("*", "Window", true, false)
	var open: Array[Window] = []
	for node: Node in windows:
		var window: Window = node as Window
		# Menus, popovers and tooltips are not where a run starts.
		if window == _dialog or not window.visible or window is Popup:
			continue
		if window.has_focus():
			return window
		if window.exclusive:
			open.append(window)
	return open.back() if not open.is_empty() else root


func _on_answered(id: int, values: Dictionary) -> void:
	var remember: bool = bool(values.get("remember", false))
	match String(_dialog.prompt["kind"]):
		"username":
			Core.answer_sign_in(id, String(values["user"]), String(values["secret"]), remember)
		"host_key":
			Core.answer_prompt(id, "yes", false)
		_:
			Core.answer_prompt(id, String(values.get("secret", "")), remember)
	values.clear()
	_show_next.call_deferred()


func _on_cancelled(id: int) -> void:
	Core.cancel_prompt(id)
	_show_next.call_deferred()


## The window holding the dialog closed: its prompt asks again elsewhere.
func _on_dialog_gone(gone: PromptDialog) -> void:
	if gone != _dialog:
		return
	var prompt: Dictionary = _dialog.prompt
	var open: bool = _dialog.visible
	_dialog = null
	if open and not prompt.is_empty():
		_queue.push_front(prompt)
		_show_next.call_deferred()
