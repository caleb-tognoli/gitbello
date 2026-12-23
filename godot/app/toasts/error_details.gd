class_name ErrorDetails
extends Node
## The Details window of an error toast (UX.md Toasts): the command that
## failed in a chip, what it printed below as selectable text, Copy for both
## and, when an action of the Git log caused it, Show in Git log. Escape
## closes it; it frees itself once closed.

## Loaded when a window opens: the form's own scripts reach `Toasts`, and a
## preload here would close the circle and leave its scene empty.
const FORM: String = "res://ui/form_dialog/form_dialog.tscn"
const LOG_THEME: StringName = &"ErrorDetails"
## How long Copy reads "Copied".
const COPIED_SEC: float = 1.2

## Puts text on the clipboard; tests replace it to record what was copied.
static var clipboard: Callable = func(text: String) -> void: DisplayServer.clipboard_set(text)

var _form: FormDialog = (load(FORM) as PackedScene).instantiate() as FormDialog
var _output: TextEdit = TextEdit.new()
var _copied: Timer = Timer.new()


func _ready() -> void:
	add_child(_form)
	# Copy keeps the window open.
	_form.dialog_hide_on_ok = false
	_copied.one_shot = true
	_copied.wait_time = COPIED_SEC
	_copied.timeout.connect(func() -> void: _form.ok_button_text = tr("Copy"))
	add_child(_copied)
	_form.visibility_changed.connect(func() -> void:
		if not _form.visible:
			queue_free())


## Shows what git printed (`printed`) running `command` ("" for none).
## `show_in_log` opens the action that failed in the Git log, when there is
## one.
func open(title: String, command: String, printed: String, show_in_log: Callable = Callable()) -> void:
	var all: String = printed if command.is_empty() else "git %s\n\n%s" % [command, printed]
	_form.begin(title, "Copy", func(_values: Dictionary) -> void:
		clipboard.call(all)
		_form.ok_button_text = tr("Copied")
		_copied.start())
	_form.set_ok_icon(AppTheme.icon(&"ActionCopy"))
	_form.cancel_button_text = tr("Close")
	_form.wide()
	if not command.is_empty():
		_add_command(command)
	_output.name = "ErrorDetails"
	_output.theme_type_variation = &"DiagnosticOutput"
	_output.editable = false
	_output.wrap_mode = TextEdit.LINE_WRAPPING_BOUNDARY
	_output.text = printed
	_output.custom_minimum_size.y = _output_height(printed)
	_output.gui_input.connect(func(event: InputEvent) -> void:
		if event.is_action_pressed(&"ui_cancel"):
			_output.accept_event()
			_form.hide())
	_form.add_control("output", "", _output)
	if show_in_log.is_valid():
		_form.set_alternative("Show in Git log", show_in_log).icon = AppTheme.icon(&"Terminal")
	_form.open()


func form() -> FormDialog:
	return _form


func output() -> TextEdit:
	return _output


## The command's chip, cut with an ellipsis where the window ends.
func _add_command(command: String) -> void:
	var text: String = "git " + command
	var row: HBoxContainer = _form.add_subject(&"Terminal", text, [], "", "", text)
	for node: Node in row.find_children("*", "Label", true, false):
		var label: Label = node as Label
		var width: float = label.get_combined_minimum_size().x
		label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		label.custom_minimum_size.x = minf(width, float(_form.get_theme_constant(&"command_width", LOG_THEME)))


## As tall as the text, between a few lines and what the app's window holds.
func _output_height(text: String) -> float:
	var line: float = float(_output.get_line_height())
	var most: float = minf(float(_form.get_theme_constant(&"max_height", LOG_THEME)),
			get_tree().root.get_visible_rect().size.y * 0.55)
	return clampf(line * (text.count("\n") + 2), float(_form.get_theme_constant(&"min_height", LOG_THEME)), most)
