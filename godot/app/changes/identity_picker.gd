class_name IdentityPicker
extends PopupPanel
## Commit as… (UX.md Commit identity): the identities in use, the global one
## and the one in effect in each Home repository, a row each with its avatar,
## the current one ticked; then Edit name and email…. A click or Enter picks.

## An identity was picked: `global` when it is the global config's own.
signal chosen(name: String, email: String, global: bool)
## Edit name and email… was chosen.
signal edit_requested()

const AVATAR_SIZE: float = 18.0

var session: RepoSession = null
var _rows: VBoxContainer = VBoxContainer.new()
## Who the worktree commits as now: `{name, email}` (empty when nobody).
var _current: Dictionary = {}


func _ready() -> void:
	theme_type_variation = &"WorktreeListPanel"
	_rows.theme_type_variation = &"WorktreeListRows"
	add_child(_rows)
	Core.identities_loaded.connect(func() -> void:
		if visible:
			fill(Core.identities()))


## Opens above `anchor` (the commit row sits at the bottom of the window),
## from its left edge, with who the worktree commits as now; the list is read
## again in the background and fills in when it arrives.
func open_above(anchor: Control, current: Dictionary) -> void:
	_current = current
	fill(Core.identities())
	Core.load_identities()
	var scale: float = anchor.get_window().content_scale_factor
	popup(Rect2i(Vector2i(anchor.get_screen_transform() * Vector2.ZERO), Vector2i.ZERO))
	reset_size()
	size = Vector2i(Vector2(size) * scale)
	var corner: Vector2 = anchor.get_screen_transform() * Vector2.ZERO
	position = Vector2i(corner) - Vector2i(0, size.y)
	_focus_current.call_deferred()


## Builds a row per identity of `known` (`Core.identities()`), the current
## one first when the list lacks it, and Edit name and email….
func fill(known: Array[Dictionary]) -> void:
	for child: Node in _rows.get_children():
		_rows.remove_child(child)
		child.queue_free()
	var listed: Array[Dictionary] = known.duplicate()
	var email: String = String(_current.get("email", ""))
	if not email.is_empty() and _index_of(listed, String(_current.get("name", "")), email) < 0:
		listed.push_front({"name": _current["name"], "email": email, "global": false})
	for identity: Dictionary in listed:
		var row: Button = _row(identity)
		_rows.add_child(row)
		_fit(row)
	_rows.add_child(HSeparator.new())
	var edit: Button = Button.new()
	edit.theme_type_variation = &"WorktreeListRow"
	edit.alignment = HORIZONTAL_ALIGNMENT_LEFT
	edit.focus_mode = Control.FOCUS_ALL
	edit.icon = AppTheme.icon(&"Rename")
	edit.text = tr("Edit name and email…")
	edit.name = "EditIdentity"
	edit.pressed.connect(func() -> void:
		hide()
		edit_requested.emit())
	_rows.add_child(edit)
	if visible:
		reset_size()


func _row(identity: Dictionary) -> Button:
	var name_text: String = String(identity["name"])
	var email: String = String(identity["email"])
	var row: Button = Button.new()
	row.theme_type_variation = &"WorktreeListRow"
	row.focus_mode = Control.FOCUS_ALL
	row.set_meta(&"identity", identity)
	row.tooltip_text = tr("Global setting") if bool(identity.get("global", false)) else ""
	var box: HBoxContainer = HBoxContainer.new()
	box.theme_type_variation = &"WorktreeListLine"
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var avatar: AvatarView = AvatarView.new(name_text, email, AVATAR_SIZE)
	avatar.session = session
	avatar.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	box.add_child(avatar)
	var label: Label = Label.new()
	label.text = name_text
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
	check.modulate.a = 1.0 if _is_current(name_text, email) else 0.0
	box.add_child(check)
	row.add_child(box)
	row.pressed.connect(func() -> void:
		hide()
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
		if row != null and row.has_meta(&"identity"):
			var identity: Dictionary = row.get_meta(&"identity")
			if _is_current(String(identity["name"]), String(identity["email"])):
				row.grab_focus()
				return
	for child: Node in _rows.get_children():
		if child is Button:
			(child as Button).grab_focus()
			return


## The rows as "name <email>", "✓" before the current one (for tests).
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
		var mark: String = "✓ " if _is_current(String(identity["name"]), String(identity["email"])) else ""
		out.append("%s%s <%s>" % [mark, identity["name"], identity["email"]])
	return out


## Picks the row whose email is `email` as a click would (for tests).
func choose(email: String) -> bool:
	for child: Node in _rows.get_children():
		var row: Button = child as Button
		if row != null and row.has_meta(&"identity") \
				and String((row.get_meta(&"identity") as Dictionary)["email"]) == email:
			row.pressed.emit()
			return true
	return false
