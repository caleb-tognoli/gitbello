class_name VersionChip
extends Button
## The version a preview shows (as a `VersionButton`'s: a spec and its name),
## right after its file's path (`VersionedPath`): its icon and its name, cut
## when there is no room. Hidden for the working copy. A click opens the
## picker (the view connects it to `VersionButton.open_picker`).

const THEME_TYPE: StringName = &"VersionChip"

var session: RepoSession = null

var _spec: String = ""
var _name: String = ""


func _init() -> void:
	theme_type_variation = THEME_TYPE
	focus_mode = Control.FOCUS_NONE
	clip_text = true
	text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	alignment = HORIZONTAL_ALIGNMENT_LEFT
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	hide()


## Shows the version `spec`, named `version_name` ("" hides the chip).
func show_version(spec: String, version_name: String) -> void:
	_spec = spec
	_name = version_name
	text = VersionButton.label_of(spec, version_name)
	icon = AppTheme.tintable_icon(VersionButton.icon_name(spec))
	tooltip_text = text
	visible = not spec.is_empty()
	if get_parent() is Container:
		(get_parent() as Container).queue_sort()


## The width its whole name takes.
func full_width() -> float:
	var font_size: int = get_theme_font_size(&"font_size")
	return ceilf(get_theme_stylebox(&"normal").get_minimum_size().x + float(get_theme_constant(&"icon_max_width"))
			+ float(get_theme_constant(&"h_separation"))
			+ get_theme_font(&"font").get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x) + 1.0


func _get_tooltip(_at_position: Vector2) -> String:
	return VersionButton.tooltip_of(_spec, _name, session)
