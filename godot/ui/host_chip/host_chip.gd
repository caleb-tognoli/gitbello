class_name HostChip
extends PanelContainer
## The SSH host of a repository (docs/SSH.md): a server icon and the host's
## name, after the repository's name on Home's cards and in
## Activity. Repository tabs draw the same chip themselves (`draw_on`).
## Dimmed while the host can't be reached. Style from the `HostChip` theme
## type.

const THEME_TYPE: StringName = &"HostChip"

## The host's name as shown (`ssh_location`'s `name`).
var host_name: String = "":
	set(value):
		host_name = value
		_label.text = value
## Whether the host can't be reached (Home's failed rows).
var dimmed: bool = false:
	set(value):
		dimmed = value
		if is_node_ready():
			_apply_theme()

var _icon: TextureRect = TextureRect.new()
var _label: Label = Label.new()


## A chip for the host of `path`, or null for a local path.
static func for_path(path: String) -> HostChip:
	var location: Dictionary = Core.ssh_location(path)
	if location.is_empty():
		return null
	var chip: HostChip = HostChip.new()
	chip.name = "HostChip"
	chip.host_name = String(location["name"])
	chip.tooltip_text = String(location["host"])
	return chip


## The short text of a connect error (`ssh_hosts.connect_error_dict`) on
## Home's rows, Activity and a tab's disconnected strip.
static func error_text(error: Dictionary) -> String:
	match String(error.get("class", "")):
		"unreachable":
			return TranslationServer.translate("Can't reach %s") % String(error.get("host", ""))
		"unknown_host_key":
			return TranslationServer.translate("Unknown host key")
		"changed_host_key":
			return TranslationServer.translate("Host key changed")
		"auth_failed", "password_only":
			return TranslationServer.translate("Login refused")
		"git_missing":
			return TranslationServer.translate("git missing")
		"git_too_old":
			return TranslationServer.translate("git too old")
	return TranslationServer.translate("Can't connect")


## The longer tooltip of a connect error: ssh's message, with the key's
## fingerprint for an unknown or changed one.
static func error_tooltip(error: Dictionary) -> String:
	var lines: PackedStringArray = PackedStringArray()
	var fingerprint: String = String(error.get("fingerprint", ""))
	if not fingerprint.is_empty():
		var key_type: String = String(error.get("key_type", ""))
		lines.append((key_type + " " if not key_type.is_empty() else "") + fingerprint)
	match String(error.get("class", "")):
		"auth_failed", "password_only":
			lines.append(TranslationServer.translate("Set up a key or an ssh agent for this host."))
		"git_too_old":
			lines.append(TranslationServer.translate("git %s on the host; gitbello needs 2.40 or newer.")
					% String(error.get("version", "")))
	var message: String = String(error.get("message", "")).strip_edges()
	if not message.is_empty():
		lines.append(message)
	return "\n".join(lines)


func _init() -> void:
	theme_type_variation = THEME_TYPE
	mouse_filter = Control.MOUSE_FILTER_PASS
	size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var box: HBoxContainer = HBoxContainer.new()
	box.theme_type_variation = &"HostChipBox"
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	box.add_child(_icon)
	_label.theme_type_variation = &"HostChipLabel"
	_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	box.add_child(_label)
	add_child(box)


func _ready() -> void:
	_apply_theme()


## Cuts the host's name short when the whole chip is wider than `room`.
func set_room(room: float) -> void:
	var over: float = size_of(self, host_name).x - room
	_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS if over > 0.0 else TextServer.OVERRUN_NO_TRIMMING
	_label.custom_minimum_size.x = maxf(0.0, _label.get_theme_font(&"font").get_string_size(host_name,
			HORIZONTAL_ALIGNMENT_LEFT, -1, _label.get_theme_font_size(&"font_size")).x - over) if over > 0.0 else 0.0


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_apply_theme()


func _apply_theme() -> void:
	var side: float = float(get_theme_constant(&"icon_size", THEME_TYPE))
	_icon.custom_minimum_size = Vector2(side, side)
	_icon.texture = AppTheme.icon(&"Server")
	modulate.a = float(get_theme_constant(&"dimmed_percent", THEME_TYPE)) / 100.0 if dimmed else 1.0


## Draws a chip for `text` on `item` with its top left corner at `at` and
## returns its width (RepoTabBar after a tab's title, Activity's grid);
## `faded` draws it dimmed.
static func draw_on(item: Control, at: Vector2, height: float, text: String, faded: bool = false) -> float:
	var panel: StyleBox = item.get_theme_stylebox(&"panel", THEME_TYPE)
	var alpha: float = float(item.get_theme_constant(&"dimmed_percent", THEME_TYPE)) / 100.0 if faded else 1.0
	if faded and panel is StyleBoxFlat:
		var dim: StyleBoxFlat = (panel as StyleBoxFlat).duplicate() as StyleBoxFlat
		dim.bg_color.a *= alpha
		panel = dim
	var font: Font = item.get_theme_font(&"font", &"HostChipLabel")
	var font_size: int = item.get_theme_font_size(&"font_size", &"HostChipLabel")
	var side: float = float(item.get_theme_constant(&"icon_size", THEME_TYPE))
	var gap: float = float(item.get_theme_constant(&"separation", &"HostChipBox"))
	var width: float = size_of(item, text).x
	var rect: Rect2 = Rect2(at, Vector2(width, height))
	panel.draw(item.get_canvas_item(), rect)
	var x: float = at.x + panel.get_margin(SIDE_LEFT)
	var icon: Texture2D = AppTheme.icon(&"Server")
	item.draw_texture_rect(icon, Rect2(x, at.y + (height - side) / 2.0, side, side), false, Color(1, 1, 1, alpha))
	x += side + gap
	var ascent: float = font.get_ascent(font_size)
	var text_height: float = font.get_height(font_size)
	var color: Color = item.get_theme_color(&"font_color", &"HostChipLabel")
	color.a *= alpha
	item.draw_string(font, Vector2(x, at.y + (height - text_height) / 2.0 + ascent), text,
			HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, color)
	return width


## The size of a chip for `text` as `draw_on` draws it.
static func size_of(item: Control, text: String) -> Vector2:
	var panel: StyleBox = item.get_theme_stylebox(&"panel", THEME_TYPE)
	var font: Font = item.get_theme_font(&"font", &"HostChipLabel")
	var font_size: int = item.get_theme_font_size(&"font_size", &"HostChipLabel")
	var side: float = float(item.get_theme_constant(&"icon_size", THEME_TYPE))
	var gap: float = float(item.get_theme_constant(&"separation", &"HostChipBox"))
	var text_size: Vector2 = font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size)
	return Vector2(panel.get_minimum_size().x + side + gap + text_size.x,
			panel.get_minimum_size().y + maxf(side, font.get_height(font_size)))
