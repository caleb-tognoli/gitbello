class_name ProfileRow
extends Button
## One entry of Commit profiles' left column (UX.md Commit identity): the
## avatar, then the label (a profile's) or the name with an "In use" badge
## (an identity no profile has), the email muted under it and, for a
## profile, small badges: Global, its folders, how it signs and the Home
## repositories linked to it, each with a tooltip that lists them. A click
## or Enter picks it; Up and Down move between rows.

const THEME_TYPE: StringName = &"CommitProfilesDialog"

## `profile:<id>`, `use:<email>\n<name>` or `new`.
var key: String = ""
## The profile (`Core.profiles_overview()["profiles"]`) or identity in use.
var entry: Dictionary = {}

var _avatar: AvatarView = null
var _line: HBoxContainer = HBoxContainer.new()
var _title: Label = Label.new()
var _in_use: Label = null
var _email: Label = Label.new()
var _badges: HBoxContainer = HBoxContainer.new()
var _selected: bool = false


## A row for `data`: a profile when `is_profile`, else an identity in use.
func setup(data: Dictionary, is_profile: bool) -> void:
	entry = data
	key = row_key(data, is_profile)
	name = "Row_" + key.validate_node_name()
	theme_type_variation = &"ProfileRow"
	focus_mode = Control.FOCUS_ALL
	alignment = HORIZONTAL_ALIGNMENT_LEFT
	_line.theme_type_variation = &"ProfileRowLine"
	_line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_line)
	var person: String = String(data.get("name", ""))
	var email: String = String(data.get("email", ""))
	_avatar = AvatarView.new(person, email, float(get_theme_constant(&"avatar_size", THEME_TYPE)))
	_avatar.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	_avatar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_line.add_child(_avatar)
	var texts: VBoxContainer = VBoxContainer.new()
	texts.theme_type_variation = &"ProfileRowTexts"
	texts.mouse_filter = Control.MOUSE_FILTER_IGNORE
	texts.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_line.add_child(texts)
	_title.text = String(data.get("label", "")) if is_profile else person
	_title.theme_type_variation = &"ProfileRowTitle" if is_profile else &"Label"
	_title.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_title.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if is_profile:
		texts.add_child(_title)
	else:
		var title_line: HBoxContainer = HBoxContainer.new()
		title_line.theme_type_variation = &"ProfileBadges"
		title_line.mouse_filter = Control.MOUSE_FILTER_IGNORE
		texts.add_child(title_line)
		title_line.add_child(_title)
		_in_use = Label.new()
		_in_use.name = "InUse"
		_in_use.theme_type_variation = &"ProfileInUse"
		_in_use.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		_in_use.mouse_filter = Control.MOUSE_FILTER_PASS
		title_line.add_child(_in_use)
		_translate()
	_email.text = email
	_email.theme_type_variation = &"ProfileRowEmail"
	_email.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_email.mouse_filter = Control.MOUSE_FILTER_IGNORE
	texts.add_child(_email)
	tooltip_text = person if is_profile else ""
	if is_profile:
		_badges.theme_type_variation = &"ProfileBadges"
		_badges.mouse_filter = Control.MOUSE_FILTER_IGNORE
		texts.add_child(_badges)
		_add_badges(data)
		_badges.visible = _badges.get_child_count() > 0


## The key of the row `data` makes (see `key`).
static func row_key(data: Dictionary, is_profile: bool) -> String:
	if is_profile:
		return "profile:" + String(data.get("id", ""))
	return "use:%s\n%s" % [String(data.get("email", "")).to_lower(), String(data.get("name", ""))]


func _ready() -> void:
	_fit()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_fit.call_deferred()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		_translate()


func _translate() -> void:
	if _in_use == null:
		return
	_in_use.text = tr("In use")
	_in_use.tooltip_text = tr("Commits as this in a repository or globally; no profile has it")


## Shows profile pictures through `session` (may be null).
func set_session(session: RepoSession) -> void:
	if _avatar != null:
		_avatar.session = session


## Marks the row as the one the form shows.
func set_selected(selected: bool) -> void:
	_selected = selected
	theme_type_variation = &"ProfileRowSelected" if selected else &"ProfileRow"


func is_selected() -> bool:
	return _selected


## The badges' texts (for tests): `Global`, `2 folders`, `SSH`, `3 repositories`,
## or `In use`.
func badge_texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	if _in_use != null:
		out.append("In use")
	for badge: Node in _badges.get_children():
		out.append(String(badge.get_meta(&"text", "")))
	return out


## The row's title (label or name) and email (for tests).
func title_text() -> String:
	return _title.text


func _add_badges(data: Dictionary) -> void:
	if bool(data.get("global", false)):
		_badge(&"Globe", tr("Global"), tr("Every repository commits as it unless a folder or the repository says otherwise"))
	var folders: PackedStringArray = PackedStringArray(data.get("folders", PackedStringArray()))
	if not folders.is_empty():
		_badge(&"Folder", str(folders.size()), "\n".join(folders),
				tr("1 folder") if folders.size() == 1 else tr("%d folders") % folders.size())
	var signing: String = String(data.get("signing", "off"))
	if signing != "off":
		_badge(&"Lock", signing.to_upper(), tr("Signs commits with %s") % String(data.get("key", "")))
	var linked: PackedStringArray = PackedStringArray(data.get("linked", PackedStringArray()))
	if not linked.is_empty():
		var linked_text: String = tr("1 repository") if linked.size() == 1 else tr("%d repositories") % linked.size()
		_badge(&"Link", str(linked.size()), tr("Set in these repositories:") + "\n" + "\n".join(linked), linked_text)


## A badge: a small icon and `caption`; `tip` as its tooltip, `meta` what
## tests read (the caption when empty).
func _badge(icon_name: StringName, caption: String, tip: String, meta: String = "") -> void:
	var badge: HBoxContainer = HBoxContainer.new()
	badge.theme_type_variation = &"ProfileBadge"
	badge.tooltip_text = tip
	badge.mouse_filter = Control.MOUSE_FILTER_PASS
	badge.set_meta(&"text", meta if not meta.is_empty() else caption)
	var icon_rect: TextureRect = TextureRect.new()
	icon_rect.texture = AppTheme.tintable_icon(icon_name)
	icon_rect.modulate = get_theme_color(&"badge_color", THEME_TYPE)
	icon_rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	var side: float = float(get_theme_constant(&"badge_icon", THEME_TYPE))
	icon_rect.custom_minimum_size = Vector2(side, side)
	icon_rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	icon_rect.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	icon_rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	badge.add_child(icon_rect)
	var label: Label = Label.new()
	label.text = caption
	label.theme_type_variation = &"ProfileBadgeText"
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	badge.add_child(label)
	_badges.add_child(badge)


## A button's children don't size it: makes room for the line inside the
## row's margins.
func _fit() -> void:
	var style: StyleBox = get_theme_stylebox(&"normal")
	_line.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_line.offset_left = style.get_margin(SIDE_LEFT)
	_line.offset_top = style.get_margin(SIDE_TOP)
	_line.offset_right = -style.get_margin(SIDE_RIGHT)
	_line.offset_bottom = -style.get_margin(SIDE_BOTTOM)
	# The name gives way before the In use badge does.
	if _in_use != null:
		var font: Font = _title.get_theme_font(&"font")
		var natural: float = font.get_string_size(_title.text, HORIZONTAL_ALIGNMENT_LEFT, -1.0,
				_title.get_theme_font_size(&"font_size")).x
		var room: float = float(get_theme_constant(&"list_width", THEME_TYPE) - get_theme_constant(&"avatar_size", THEME_TYPE)) \
				- _in_use.get_combined_minimum_size().x - 40.0
		_title.custom_minimum_size.x = ceilf(minf(natural, maxf(room, 40.0)))
	# The width follows the column; only the height comes from the line.
	custom_minimum_size = Vector2(0.0, _line.get_combined_minimum_size().y + style.get_minimum_size().y)
