class_name IdentityPicker
extends PopupPanel
## Commit as… (UX.md Commit identity): the saved profiles (avatar, label,
## email; the name in the tooltip), then the identities in use that no
## profile has (the global one and the one in effect in each Home
## repository), the current one ticked; then Commit profiles…. A click or
## Enter picks.

## An identity in use was picked: `global` when it is the global config's own.
signal chosen(name: String, email: String, global: bool)
## A saved profile was picked.
signal profile_chosen(id: String)

const AVATAR_SIZE: float = 18.0

var session: RepoSession = null
var _rows: VBoxContainer = VBoxContainer.new()
## Who the worktree commits as now: `{name, email, profile}` (empty when
## nobody; `profile` the id of the profile in effect, or "").
var _current: Dictionary = {}


func _ready() -> void:
	theme_type_variation = &"WorktreeListPanel"
	_rows.theme_type_variation = &"WorktreeListRows"
	add_child(_rows)
	Core.identities_loaded.connect(func() -> void:
		if visible:
			fill(Core.profiles_overview()))


## Opens above `anchor` (the commit row sits at the bottom of the window),
## from its left edge, with who the worktree commits as now; the list is read
## again in the background and fills in when it arrives.
func open_above(anchor: Control, current: Dictionary) -> void:
	_current = current
	fill(Core.profiles_overview())
	Core.load_identities()
	var scale: float = anchor.get_window().content_scale_factor
	popup(Rect2i(Vector2i(anchor.get_screen_transform() * Vector2.ZERO), Vector2i.ZERO))
	reset_size()
	size = Vector2i(Vector2(size) * scale)
	var corner: Vector2 = anchor.get_screen_transform() * Vector2.ZERO
	position = Vector2i(corner) - Vector2i(0, size.y)
	_focus_current.call_deferred()


## Builds a row per saved profile and per identity in use of `overview`
## (`Core.profiles_overview()`), the current one among them when the list
## lacks it, then Commit profiles….
func fill(overview: Dictionary) -> void:
	for child: Node in _rows.get_children():
		_rows.remove_child(child)
		child.queue_free()
	var profiles: Array[Dictionary] = []
	for value: Variant in overview.get("profiles", []) as Array:
		profiles.append(value as Dictionary)
	var listed: Array[Dictionary] = []
	for value: Variant in overview.get("in_use", []) as Array:
		listed.append(value as Dictionary)
	var email: String = String(_current.get("email", ""))
	var name_text: String = String(_current.get("name", ""))
	if not email.is_empty() and _index_of(listed, name_text, email) < 0 and _index_of(profiles, name_text, email) < 0:
		listed.push_front({"name": name_text, "email": email, "global": false})
	var ticked: String = _ticked_key(profiles, listed)
	for profile: Dictionary in profiles:
		_add_row(_row(profile, true, ticked == "profile:" + String(profile["id"])))
	if not profiles.is_empty() and not listed.is_empty():
		_rows.add_child(HSeparator.new())
	for identity: Dictionary in listed:
		_add_row(_row(identity, false, ticked == _use_key(identity)))
	_rows.add_child(HSeparator.new())
	_rows.add_child(_action_row(&"changes.commit_profiles", "CommitProfiles"))
	if visible:
		reset_size()


func _add_row(row: Button) -> void:
	_rows.add_child(row)
	_fit(row)


## The row to tick: the profile in effect, else the row whose name and
## email are who commits.
func _ticked_key(profiles: Array[Dictionary], listed: Array[Dictionary]) -> String:
	var profile: String = String(_current.get("profile", ""))
	for item: Dictionary in profiles:
		if not profile.is_empty() and String(item["id"]) == profile:
			return "profile:" + profile
	for item: Dictionary in profiles:
		if _is_current(String(item["name"]), String(item["email"])):
			return "profile:" + String(item["id"])
	for item: Dictionary in listed:
		if _is_current(String(item["name"]), String(item["email"])):
			return _use_key(item)
	return ""


static func _use_key(identity: Dictionary) -> String:
	return "use:%s\n%s" % [String(identity["email"]).to_lower(), identity["name"]]


## Commit profiles…: runs action `id`.
func _action_row(id: StringName, node_name: String) -> Button:
	var row: Button = Button.new()
	row.name = node_name
	row.theme_type_variation = &"WorktreeListRow"
	row.alignment = HORIZONTAL_ALIGNMENT_LEFT
	row.focus_mode = Control.FOCUS_ALL
	row.icon = Actions.icon(id)
	row.text = Actions.get_action(id).label
	row.pressed.connect(func() -> void:
		hide()
		Actions.run_action(id))
	return row


## A profile's row (`is_profile`: avatar, label, email; the name in its
## tooltip) or an identity's (avatar, name, email), ticked when `current`.
func _row(identity: Dictionary, is_profile: bool, current: bool) -> Button:
	var name_text: String = String(identity["name"])
	var email: String = String(identity["email"])
	var row: Button = Button.new()
	row.theme_type_variation = &"WorktreeListRow"
	row.focus_mode = Control.FOCUS_ALL
	row.set_meta(&"identity", identity)
	row.set_meta(&"profile", is_profile)
	row.set_meta(&"current", current)
	if is_profile:
		row.tooltip_text = name_text + ("\n" + tr("Global setting") if bool(identity.get("global", false)) else "")
	else:
		row.tooltip_text = tr("Global setting") if bool(identity.get("global", false)) else ""
	var box: HBoxContainer = HBoxContainer.new()
	box.theme_type_variation = &"WorktreeListLine"
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var avatar: AvatarView = AvatarView.new(name_text, email, AVATAR_SIZE)
	avatar.session = session
	avatar.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	box.add_child(avatar)
	var label: Label = Label.new()
	label.text = String(identity["label"]) if is_profile else name_text
	if is_profile:
		label.theme_type_variation = &"ProfileRowTitle"
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	box.add_child(label)
	var address: Label = Label.new()
	address.text = email
	address.theme_type_variation = &"DimLabel"
	address.mouse_filter = Control.MOUSE_FILTER_IGNORE
	address.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	box.add_child(address)
	var check: TextureRect = TextureRect.new()
	check.texture = get_theme_icon(&"radio_checked", &"PopupMenu")
	check.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	check.mouse_filter = Control.MOUSE_FILTER_IGNORE
	check.modulate.a = 1.0 if current else 0.0
	box.add_child(check)
	row.add_child(box)
	var id: String = String(identity.get("id", ""))
	row.pressed.connect(func() -> void:
		hide()
		if is_profile:
			profile_chosen.emit(id)
		else:
			chosen.emit(name_text, email, bool(identity.get("global", false))))
	return row


## A button's children don't size it: makes room for the row's line (once
## the row is in the tree, so the theme applies).
static func _fit(row: Button) -> void:
	var line: HBoxContainer = row.get_child(0) as HBoxContainer
	var style: StyleBox = row.get_theme_stylebox(&"normal")
	line.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	line.offset_left = style.get_margin(SIDE_LEFT)
	line.offset_top = style.get_margin(SIDE_TOP)
	line.offset_right = -style.get_margin(SIDE_RIGHT)
	line.offset_bottom = -style.get_margin(SIDE_BOTTOM)
	row.custom_minimum_size = line.get_combined_minimum_size() + style.get_minimum_size()


func _is_current(name_text: String, email: String) -> bool:
	return name_text == String(_current.get("name", "")) \
			and email.to_lower() == String(_current.get("email", "")).to_lower()


static func _index_of(list: Array[Dictionary], name_text: String, email: String) -> int:
	for i: int in list.size():
		if String(list[i]["name"]) == name_text and String(list[i]["email"]).to_lower() == email.to_lower():
			return i
	return -1


func _focus_current() -> void:
	for child: Node in _rows.get_children():
		var row: Button = child as Button
		if row != null and bool(row.get_meta(&"current", false)):
			row.grab_focus()
			return
	for child: Node in _rows.get_children():
		if child is Button:
			(child as Button).grab_focus()
			return


## The rows as "label <email>" (a profile) or "name <email>", "✓ " before
## the current one, then the actions' labels (for tests).
func labels() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for child: Node in _rows.get_children():
		var row: Button = child as Button
		if row == null:
			continue
		if not row.has_meta(&"identity"):
			out.append(row.text)
			continue
		var identity: Dictionary = row.get_meta(&"identity")
		var mark: String = "✓ " if bool(row.get_meta(&"current", false)) else ""
		var heading: String = String(identity["label"]) if bool(row.get_meta(&"profile", false)) else String(identity["name"])
		out.append("%s%s <%s>" % [mark, heading, identity["email"]])
	return out


## Picks the identity in use whose email is `email` as a click would (for
## tests).
func choose(email: String) -> bool:
	return _press(func(identity: Dictionary, is_profile: bool) -> bool:
		return not is_profile and String(identity["email"]) == email)


## Picks the profile labelled `label` as a click would (for tests).
func choose_profile(label: String) -> bool:
	return _press(func(identity: Dictionary, is_profile: bool) -> bool:
		return is_profile and String(identity["label"]) == label)


func _press(matches: Callable) -> bool:
	for child: Node in _rows.get_children():
		var row: Button = child as Button
		if row != null and row.has_meta(&"identity") \
				and bool(matches.call(row.get_meta(&"identity"), bool(row.get_meta(&"profile", false)))):
			row.pressed.emit()
			return true
	return false
