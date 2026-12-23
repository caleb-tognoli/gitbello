class_name SshCheckRow
extends HBoxContainer
## What a check of an SSH host found (docs/SSH.md), under the fields of Open
## on SSH host…, Clone and Scan: a spinner while it runs, then an icon and a
## line. A connect error shows its short text; an unknown host key also its
## fingerprint and Trust.

## The host's key was trusted: check again.
signal trusted()

var _icon: TextureRect = TextureRect.new()
var _spinner: LoadingSpinner = LoadingSpinner.new()
var _text: Label = Label.new()
var _trust: Button = Button.new()
## The unknown key's error (`{host, fingerprint, …}`) Trust is for.
var _error: Dictionary = {}
var _job: int = -1


func _init() -> void:
	theme_type_variation = &"WarningRow"
	_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_text.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_text.mouse_filter = Control.MOUSE_FILTER_PASS
	_trust.theme_type_variation = &"ToolbarButton"
	_trust.focus_mode = Control.FOCUS_NONE
	_trust.pressed.connect(_on_trust)
	for control: Control in [_icon, _spinner, _text, _trust]:
		add_child(control)
	show_nothing()


func _ready() -> void:
	var side: float = float(get_theme_constant(&"icon_size", &"Home"))
	_icon.custom_minimum_size = Vector2(side, side)
	# A wrapping label with no width asks for a line per letter, and a dialog
	# that grew for it stays tall.
	_text.custom_minimum_size.x = float(get_theme_constant(&"note_width", FormDialog.THEME_TYPE))
	Core.repository_job_finished.connect(_on_job_finished)


## The line's text ("" while nothing shows).
func text() -> String:
	return _text.text


func trust_button() -> Button:
	return _trust


func is_empty() -> bool:
	return _text.text.is_empty()


func show_nothing() -> void:
	_show(&"", &"DimLabel", "")


func show_busy(host: String) -> void:
	_show(&"", &"DimLabel", tr("Checking %s…") % host)
	_spinner.visible = true


func show_good(line: String) -> void:
	_show(&"StatusSuccess", &"AccentLabel", line)
	# In the line's colour: the icon keeps its light grey in the light theme.
	_icon.self_modulate = _text.get_theme_color(&"font_color")


func show_bad(line: String, tip: String = "") -> void:
	_show(&"StatusWarning", &"ErrorLabel", line, tip)


## A connect error (`ssh_hosts.connect_error_dict`).
func show_error(error: Dictionary) -> void:
	var line: String = HostChip.error_text(error)
	var unknown: bool = String(error.get("class", "")) == "unknown_host_key"
	if unknown:
		line = "%s · %s\n%s" % [line, String(error.get("key_type", "")), String(error.get("fingerprint", ""))]
	show_bad(line, HostChip.error_tooltip(error))
	_error = error
	_trust.visible = unknown
	_trust.text = tr("Trust")
	_trust.disabled = _job >= 0


func _show(icon: StringName, tone: StringName, line: String, tip: String = "") -> void:
	_error = {}
	_trust.visible = false
	_spinner.visible = false
	_icon.visible = icon != &""
	_icon.texture = AppTheme.icon(icon) if icon != &"" else null
	_icon.self_modulate = Color.WHITE
	_text.text = line
	_text.theme_type_variation = tone
	_text.tooltip_text = tip


func _on_trust() -> void:
	_job = Core.trust_ssh_host(String(_error.get("host", "")), String(_error.get("fingerprint", "")))
	_trust.disabled = _job >= 0


func _on_job_finished(job: int, _path: String, _label: String, _ok: bool, _job_error: Dictionary) -> void:
	if job == _job:
		_job = -1
		_trust.disabled = false
		trusted.emit()
