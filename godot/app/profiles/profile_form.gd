class_name ProfileForm
extends VBoxContainer
## The selected entry's form in Commit profiles (UX.md Commit identity), in
## three groups split by lines: Label (the email's domain when left empty),
## Name, Email; Signing (Off | SSH | GPG, then the key: `~/.ssh`'s public
## keys and Browse…, or the GPG secret keys, or a key id when gpg lists
## none); Folders as chips with × and a +. A profile's ⋯ (Use as global,
## Remove) ends the Label line. Under the folders, a line says when Home
## repositories under its folders commit as someone else, with Use <label>.
## Nothing is saved until Save; Revert puts the entry back.

## Save (or Save as profile) was pressed with valid values.
signal save_pressed()
## Revert was pressed.
signal revert_pressed()
## The ⋯ menu's `global` or `remove`.
signal menu_chosen(id: String)
## Use <label> on the overrides line.
signal overrides_pressed()
## The values changed (typed or picked), or were put back.
signal edited()

const THEME_TYPE: StringName = &"CommitProfilesDialog"
const SIGNING: PackedStringArray = ["off", "ssh", "gpg"]
## The key list's last item: pick a public key file.
const BROWSE_ID: int = 1000

## `profile`, `use` (an identity in use, saved as a new profile) or `new`.
var mode: String = ""
## What the form started from (`values()`'s shape).
var _start: Dictionary = {}
## `Core.signing_keys()`.
var _keys: Dictionary = {}
var _folders: PackedStringArray = PackedStringArray()
## The key the list shows (a list's choice, or the GPG field's text).
var _key: String = ""
var _global: bool = false
## The form's groups: identity (Label, Name, Email), signing (Signing,
## Key) and folders, with a line between them.
var _identity: GridContainer = GridContainer.new()
var _signing_grid: GridContainer = GridContainer.new()
var _folders_grid: GridContainer = GridContainer.new()
var _folders_label: Label = null
var _label: LineEdit = LineEdit.new()
var _name: LineEdit = LineEdit.new()
var _email: LineEdit = LineEdit.new()
var _signing: SegmentedControl = SegmentedControl.new()
var _key_label: Label = null
var _key_row: HBoxContainer = HBoxContainer.new()
var _key_list: OptionButton = OptionButton.new()
var _key_field: LineEdit = LineEdit.new()
var _chips: HFlowContainer = HFlowContainer.new()
var _add_folder: Button = Button.new()
var _more: MenuButton = MenuButton.new()
var _overrides: HBoxContainer = HBoxContainer.new()
var _overrides_text: Label = Label.new()
var _overrides_button: Button = Button.new()
var _error: Label = Label.new()
var _revert: Button = Button.new()
var _save: Button = Button.new()
## Field labels, kept to translate them again.
var _captions: Dictionary[Label, String] = {}


func _ready() -> void:
	add_theme_constant_override(&"separation", get_theme_constant(&"form_separation", THEME_TYPE))
	for grid: GridContainer in [_identity, _signing_grid, _folders_grid]:
		grid.columns = 2
		grid.add_theme_constant_override(&"h_separation", get_theme_constant(&"label_separation", THEME_TYPE))
		grid.add_theme_constant_override(&"v_separation", get_theme_constant(&"row_separation", THEME_TYPE))
		if grid != _identity:
			add_child(HSeparator.new())
		add_child(grid)
	var label_line: HBoxContainer = HBoxContainer.new()
	_label.name = "Label"
	_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	label_line.add_child(_label)
	_more.name = "More"
	_more.icon = AppTheme.icon(&"More")
	_more.flat = true
	_more.about_to_popup.connect(_fill_menu)
	_more.get_popup().id_pressed.connect(func(id: int) -> void:
		menu_chosen.emit("global" if id == 0 else "remove"))
	label_line.add_child(_more)
	_row("Label", label_line, _identity)
	_name.name = "Name"
	_row("Name", _name, _identity)
	_email.name = "Email"
	_email.placeholder_text = "you@example.com"
	_row("Email", _email, _identity)
	for line: LineEdit in [_label, _name, _email]:
		line.text_changed.connect(func(_text: String) -> void: _changed())
		line.text_submitted.connect(func(_text: String) -> void: _submit())
	_email.text_changed.connect(func(_text: String) -> void: _update_label_placeholder())
	_signing.name = "Signing"
	_signing.add_choice("off", null, tr("Off"))
	_signing.add_choice("ssh", null, "SSH")
	_signing.add_choice("gpg", null, "GPG")
	_signing.set_value("off")
	_signing.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	_signing.selected.connect(func(id: String) -> void: set_signing(id))
	_row("Signing", _signing, _signing_grid)
	_key_list.name = "KeyList"
	_key_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_key_list.fit_to_longest_item = false
	_key_list.clip_text = true
	_key_list.item_selected.connect(_on_key_selected)
	_key_row.add_child(_key_list)
	_key_field.name = "KeyField"
	_key_field.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_key_field.placeholder_text = "3AA5C34371567BD2"
	_key_field.text_changed.connect(func(text: String) -> void:
		_key = text.strip_edges()
		_changed())
	_key_row.add_child(_key_field)
	_key_label = _row("Key", _key_row, _signing_grid)
	_chips.name = "Folders"
	_chips.add_theme_constant_override(&"h_separation", 4)
	_chips.add_theme_constant_override(&"v_separation", 4)
	_chips.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	# Centred when the caption is taller than a line of chips (a lone +).
	_chips.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_add_folder.name = "AddFolder"
	_add_folder.icon = AppTheme.icon(&"Add")
	_add_folder.theme_type_variation = &"FoldedPatternAdd"
	_add_folder.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_add_folder.pressed.connect(browse_folder)
	_folders_label = _row("Folders", _chips, _folders_grid)
	# The + is in the tree from the start, so it is freed with the form.
	_fill_chips()
	_overrides.name = "Overrides"
	_overrides.theme_type_variation = &"WarningRow"
	var warning: TextureRect = TextureRect.new()
	warning.texture = AppTheme.tintable_icon(&"StatusWarning")
	warning.modulate = get_theme_color(&"warning_color", THEME_TYPE)
	warning.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	_overrides.add_child(warning)
	_overrides_text.theme_type_variation = &"WarningLabel"
	_overrides_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_overrides_text.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_overrides_text.mouse_filter = Control.MOUSE_FILTER_PASS
	_overrides.add_child(_overrides_text)
	_overrides_button.name = "UseHere"
	_overrides_button.pressed.connect(func() -> void: overrides_pressed.emit())
	_overrides.add_child(_overrides_button)
	_overrides.visible = false
	add_child(_overrides)
	_error.name = "Error"
	_error.theme_type_variation = &"ErrorLabel"
	_error.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_error.visible = false
	add_child(_error)
	var spacer: Control = Control.new()
	spacer.size_flags_vertical = Control.SIZE_EXPAND_FILL
	add_child(spacer)
	var buttons: HBoxContainer = HBoxContainer.new()
	buttons.alignment = BoxContainer.ALIGNMENT_END
	_revert.name = "Revert"
	_revert.pressed.connect(func() -> void: revert_pressed.emit())
	buttons.add_child(_revert)
	_save.name = "Save"
	_save.theme_type_variation = &"PrimaryButton"
	_save.pressed.connect(_submit)
	buttons.add_child(_save)
	add_child(buttons)
	_translate()


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_translate()
		_fill_keys()
		_update_buttons()


## Shows `data` (`Core.profiles_overview()`'s profile or identity in use,
## or {} for a new profile) as `kind` (`profile`, `use` or `new`).
func show_entry(data: Dictionary, kind: String) -> void:
	mode = kind
	_global = bool(data.get("global", false)) and kind == "profile"
	var email: String = String(data.get("email", ""))
	_start = {
		"id": String(data.get("id", "")) if kind == "profile" else "",
		"label": String(data.get("label", "")) if kind == "profile" else "",
		"name": String(data.get("name", "")),
		"email": email,
		"signing": String(data.get("signing", "off")) if kind == "profile" else "off",
		"key": String(data.get("key", "")) if kind == "profile" else "",
		"folders": PackedStringArray(data.get("folders", PackedStringArray())) if kind == "profile" else PackedStringArray(),
	}
	_load(_start)
	_more.visible = kind == "profile"
	set_error("")
	set_overrides([], "")


## Whether the shown profile is the global identity (its ⋯ menu), without
## touching the values being edited.
func set_global(on: bool) -> void:
	_global = on and mode == "profile"


## Puts the values back to what the entry started from.
func revert() -> void:
	_load(_start)
	set_error("")


## The values as `Core.save_profile` takes them; an empty label is the
## email's domain.
func values() -> Dictionary:
	var label: String = _label.text.strip_edges()
	if label.is_empty():
		label = domain_of(_email.text)
	var signing: String = _signing.value()
	return {
		"id": String(_start.get("id", "")),
		"label": label,
		"name": _name.text.strip_edges(),
		"email": _email.text.strip_edges(),
		"signing": signing,
		"key": _key if signing != "off" else "",
		"folders": _folders.duplicate(),
	}


## Whether the values differ from what the entry started from (a new
## profile or an identity in use is always unsaved).
func is_dirty() -> bool:
	if mode != "profile":
		return true
	var now: Dictionary = values()
	for key: String in ["label", "name", "email", "signing", "key"]:
		if String(now[key]) != String(_start[key]):
			return true
	return PackedStringArray(now["folders"]) != PackedStringArray(_start["folders"])


## Whether a profile was changed, or a new one was typed in: what closing
## or picking another entry would lose.
func has_unsaved() -> bool:
	if mode == "profile":
		return is_dirty()
	if mode == "new":
		return not (_label.text.strip_edges().is_empty() and _name.text.strip_edges().is_empty()
				and _email.text.strip_edges().is_empty() and _folders.is_empty())
	# An identity in use: only once something was added to it.
	return _label.text.strip_edges() != "" or _signing.value() != "off" or not _folders.is_empty() \
			or _name.text.strip_edges() != String(_start["name"]) or _email.text.strip_edges() != String(_start["email"])


## What stops Save, or "" (translated).
func block_reason() -> String:
	var now: Dictionary = values()
	if String(now["name"]).is_empty():
		return tr("Enter a name")
	if not String(now["email"]).contains("@"):
		return tr("Enter an email address")
	if String(now["label"]).is_empty():
		return tr("Enter a label")
	if String(now["signing"]) != "off" and String(now["key"]).is_empty():
		return tr("Choose a key")
	if mode == "profile" and not is_dirty():
		return tr("Nothing changed")
	return ""


## The domain of `email` (what an empty label saves as).
static func domain_of(email: String) -> String:
	var at: int = email.find("@")
	return email.substr(at + 1).strip_edges() if at >= 0 else ""


## Shows an error under the fields ("" hides it).
func set_error(text: String) -> void:
	_error.text = text
	_error.visible = not text.is_empty()


## The overrides line for `overrides` (`Core.folder_overrides`), naming the
## profile `label`; hidden when there are none.
func set_overrides(overrides: Array[Dictionary], label: String) -> void:
	var repos: PackedStringArray = PackedStringArray()
	var where_list: PackedStringArray = PackedStringArray()
	for item: Dictionary in overrides:
		where_list.append(String(item["folder"]))
		repos.append_array(PackedStringArray(item["repos"]))
	_overrides.visible = not repos.is_empty()
	if repos.is_empty():
		return
	var where: String = short_path(where_list[0], float(get_theme_constant(&"chip_max_width", THEME_TYPE))) \
			if where_list.size() == 1 else tr("%d folders") % where_list.size()
	_overrides_text.text = (tr("1 repository under %s commits as someone else") % where if repos.size() == 1
			else tr("%d repositories under %s commit as someone else") % [repos.size(), where])
	_overrides_text.tooltip_text = "\n".join(repos)
	_overrides_button.text = tr("Use %s") % label
	_overrides_button.tooltip_text = tr("Removes their own name, email and signing:") + "\n" + "\n".join(repos)


## The overrides line's text ("" when hidden; for tests).
func overrides_text() -> String:
	return _overrides_text.text if _overrides.visible else ""


## `Core.signing_keys()` arrived: fills the key list again.
func set_keys(keys: Dictionary) -> void:
	_keys = keys
	_fill_keys()
	_update_buttons()


## Signs with `kind` (`off`, `ssh` or `gpg`), keeping the key when it fits.
func set_signing(kind: String) -> void:
	if _signing.value() != kind:
		_signing.set_value(kind)
	if kind != String(_start.get("signing", "off")):
		_key = ""
	else:
		_key = String(_start.get("key", ""))
	_fill_keys()
	_changed()


## Signs with the SSH public key file `path` (Browse…'s pick).
func set_ssh_key(path: String) -> void:
	_signing.set_value("ssh")
	_key = path.replace("\\", "/")
	_fill_keys()
	_changed()


## Signs with the GPG key `id`.
func set_gpg_key(id: String) -> void:
	_signing.set_value("gpg")
	_key = id
	_fill_keys()
	_changed()


## Adds folder `path` (the + button's pick) unless it is listed.
func add_folder(path: String) -> void:
	var folder: String = path.replace("\\", "/").trim_suffix("/")
	if folder.is_empty() or folder in _folders:
		return
	_folders.append(folder)
	_fill_chips()
	_changed()


## Removes folder `index`.
func remove_folder(index: int) -> void:
	if index < 0 or index >= _folders.size():
		return
	_folders.remove_at(index)
	_fill_chips()
	_changed()


func folders() -> PackedStringArray:
	return _folders.duplicate()


## Opens the system's folder dialog; the pick is added.
func browse_folder() -> void:
	var dialog: FileDialog = FileDialog.new()
	dialog.use_native_dialog = true
	dialog.access = FileDialog.ACCESS_FILESYSTEM
	dialog.file_mode = FileDialog.FILE_MODE_OPEN_DIR
	dialog.title = tr("Choose a folder")
	dialog.dir_selected.connect(add_folder)
	_popup_native(dialog)


## Opens the system's file dialog on `~/.ssh` for a public key.
func browse_key() -> void:
	var dialog: FileDialog = FileDialog.new()
	dialog.use_native_dialog = true
	dialog.access = FileDialog.ACCESS_FILESYSTEM
	dialog.file_mode = FileDialog.FILE_MODE_OPEN_FILE
	dialog.title = tr("Choose a public key")
	dialog.filters = PackedStringArray(["*.pub ; " + tr("Public keys")])
	var home: String = OS.get_environment("USERPROFILE") if OS.has_feature("windows") else OS.get_environment("HOME")
	if DirAccess.dir_exists_absolute(home.path_join(".ssh")):
		dialog.current_dir = home.path_join(".ssh")
	dialog.file_selected.connect(set_ssh_key)
	_popup_native(dialog)


func _popup_native(dialog: FileDialog) -> void:
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible:
			dialog.queue_free())
	add_child(dialog)
	dialog.popup_centered_ratio(0.6)


## Fields for tests and screenshots.
func field(key: String) -> Control:
	match key:
		"label":
			return _label
		"name":
			return _name
		"email":
			return _email
		"signing":
			return _signing
		"key_list":
			return _key_list
		"key_field":
			return _key_field
		"more":
			return _more
		"overrides":
			return _overrides_button
	return null


func save_button() -> Button:
	return _save


func revert_button() -> Button:
	return _revert


## The key list's items (for tests): "Browse…" last for SSH.
func key_items() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for i: int in _key_list.item_count:
		if not _key_list.is_item_separator(i):
			out.append(_key_list.get_item_text(i))
	return out


## The ⋯ menu's items as shown (for tests).
func menu_labels() -> PackedStringArray:
	_fill_menu()
	var out: PackedStringArray = PackedStringArray()
	var popup: PopupMenu = _more.get_popup()
	for i: int in popup.item_count:
		out.append(popup.get_item_text(i) + (" (disabled)" if popup.is_item_disabled(i) else ""))
	return out


func _row(caption: String, control: Control, grid: GridContainer) -> Label:
	var label: Label = Label.new()
	label.theme_type_variation = &"DimLabel"
	label.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	label.custom_minimum_size.y = _name.get_combined_minimum_size().y
	label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_captions[label] = caption
	grid.add_child(label)
	if control != _signing:
		control.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	grid.add_child(control)
	return label


func _translate() -> void:
	var widest: float = 0.0
	for label: Label in _captions:
		label.text = tr(_captions[label])
		widest = maxf(widest, _text_width(label.text))
	# Each group is a grid of its own: the captions share one width so the
	# fields line up across the lines between them.
	for label: Label in _captions:
		label.custom_minimum_size.x = ceilf(widest) + 1.0
	_more.tooltip_text = tr("More")
	_add_folder.tooltip_text = tr("Add folder")
	_revert.text = tr("Revert")
	_revert.tooltip_text = tr("Puts back the saved values")
	var off: Button = _signing.choice_button("off")
	if off != null:
		off.text = tr("Off")
	_update_label_placeholder()


func _load(data: Dictionary) -> void:
	_label.text = String(data["label"])
	_name.text = String(data["name"])
	_email.text = String(data["email"])
	_signing.set_value(String(data["signing"]))
	_key = String(data["key"])
	_folders = PackedStringArray(data["folders"]).duplicate()
	_update_label_placeholder()
	_fill_keys()
	_fill_chips()
	_update_buttons()
	edited.emit()


func _update_label_placeholder() -> void:
	var domain: String = domain_of(_email.text)
	_label.placeholder_text = domain if not domain.is_empty() else tr("Label")


## The key line: hidden when signing is off; for SSH the public keys with
## Browse…, for GPG the secret keys or, when gpg lists none, a key id field.
## The key in use stays listed even when the list lacks it.
func _fill_keys() -> void:
	var signing: String = _signing.value()
	_key_label.visible = signing != "off"
	_key_row.visible = signing != "off"
	if signing == "off":
		return
	_key_label.text = tr("Key")
	_key_list.clear()
	var listed: Array[Dictionary] = []
	if signing == "ssh":
		for value: Variant in _keys.get("ssh", []) as Array:
			var item: Dictionary = value as Dictionary
			var file: String = String(item["path"]).get_file()
			var comment: String = String(item.get("comment", ""))
			listed.append({"key": String(item["path"]),
					"text": file if comment.is_empty() else "%s · %s" % [file, comment]})
	else:
		for value: Variant in _keys.get("gpg", []) as Array:
			var item: Dictionary = value as Dictionary
			listed.append({"key": String(item["id"]), "text": "%s · %s" % [item["id"], item.get("user", "")]})
	var gpg_field: bool = signing == "gpg" and listed.is_empty() and bool(_keys.get("loaded", false))
	_key_field.visible = gpg_field
	_key_list.visible = not gpg_field
	if gpg_field:
		if _key_field.text != _key:
			_key_field.text = _key
		return
	var found: bool = _key.is_empty()
	for item: Dictionary in listed:
		found = found or String(item["key"]) == _key
	if not found:
		listed.push_front({"key": _key, "text": _key.get_file() if signing == "ssh" else _key})
	if listed.is_empty():
		_key_list.add_item(tr("No keys found") if bool(_keys.get("loaded", false)) else tr("Reading keys…"))
		_key_list.set_item_disabled(0, true)
		_key_list.set_item_metadata(0, "")
	for item: Dictionary in listed:
		_key_list.add_item(String(item["text"]))
		var index: int = _key_list.item_count - 1
		_key_list.set_item_metadata(index, String(item["key"]))
		_key_list.set_item_tooltip(index, String(item["key"]))
	if signing == "ssh":
		_key_list.add_separator()
		_key_list.add_item(tr("Browse…"), BROWSE_ID)
		_key_list.set_item_metadata(_key_list.item_count - 1, "")
	# Nothing chosen yet: the first key, as a choice the user still sees.
	if _key.is_empty() and not listed.is_empty():
		_key = String(listed[0]["key"])
	for i: int in _key_list.item_count:
		if _key_list.get_item_id(i) != BROWSE_ID and String(_key_list.get_item_metadata(i)) == _key \
				and not _key_list.is_item_separator(i):
			_key_list.select(i)
			break
	_key_list.tooltip_text = _key


func _on_key_selected(index: int) -> void:
	if _key_list.get_item_id(index) == BROWSE_ID:
		_fill_keys()
		browse_key()
		return
	_key = String(_key_list.get_item_metadata(index))
	_key_list.tooltip_text = _key
	_changed()


## A chip per folder (its full path, cut with an ellipsis when long) with
## ×, then the +.
func _fill_chips() -> void:
	for child: Node in _chips.get_children():
		_chips.remove_child(child)
		if child != _add_folder:
			child.queue_free()
	for i: int in _folders.size():
		_chips.add_child(_chip(_folders[i], i))
	_chips.add_child(_add_folder)
	# The caption is as tall as the chips' first line and centred on it, as
	# the other captions are on their fields.
	var line: float = _add_folder.get_combined_minimum_size().y
	for chip: Node in _chips.get_children():
		line = maxf(line, (chip as Control).get_combined_minimum_size().y)
	if _folders_label != null:
		_folders_label.custom_minimum_size.y = line


func _chip(folder: String, index: int) -> PanelContainer:
	var chip: PanelContainer = PanelContainer.new()
	chip.theme_type_variation = &"ProfileFolderChip"
	chip.tooltip_text = folder
	var row: HBoxContainer = HBoxContainer.new()
	row.add_theme_constant_override(&"separation", 2)
	chip.add_child(row)
	var text: Label = Label.new()
	var max_width: float = float(get_theme_constant(&"chip_max_width", THEME_TYPE))
	text.text = short_path(folder, max_width)
	text.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	text.mouse_filter = Control.MOUSE_FILTER_PASS
	text.custom_minimum_size.x = minf(ceilf(_text_width(text.text)) + 1.0, max_width)
	row.add_child(text)
	var remove: Button = Button.new()
	remove.icon = AppTheme.icon(&"Close")
	remove.theme_type_variation = &"FoldedPatternRemove"
	remove.tooltip_text = tr("Remove folder")
	remove.pressed.connect(func() -> void: remove_folder(index))
	row.add_child(remove)
	return chip


## `path` as a chip shows it: the home folder as `~`, then leading folders
## dropped for "…/" until it fits `max_width`, so the folder's own name stays.
func short_path(path: String, max_width: float) -> String:
	var home: String = (OS.get_environment("USERPROFILE") if OS.has_feature("windows")
			else OS.get_environment("HOME")).replace("\\", "/").trim_suffix("/")
	var shown: String = path
	var windows: bool = OS.has_feature("windows")
	var compared: String = shown.to_lower() if windows else shown
	if not home.is_empty() and (compared == (home.to_lower() if windows else home)
			or compared.begins_with((home.to_lower() if windows else home) + "/")):
		shown = "~" + shown.substr(home.length())
	if _text_width(shown) <= max_width:
		return shown
	var parts: PackedStringArray = shown.split("/", false)
	for first: int in range(1, parts.size()):
		var tail: String = "…/" + "/".join(parts.slice(first))
		if _text_width(tail) <= max_width or first == parts.size() - 1:
			return tail
	return shown


func _text_width(text: String) -> float:
	var font: Font = get_theme_font(&"font", &"Label")
	return font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1.0, get_theme_font_size(&"font_size", &"Label")).x


func _fill_menu() -> void:
	var popup: PopupMenu = _more.get_popup()
	popup.clear()
	popup.add_icon_item(AppTheme.icon(&"Globe"), tr("Use as global"), 0)
	popup.set_item_disabled(0, _global)
	if _global:
		popup.set_item_tooltip(0, tr("Already the global identity"))
	popup.add_icon_item(AppTheme.icon(&"Remove"), tr("Remove…"), 1)


func _changed() -> void:
	_update_buttons()
	edited.emit()


func _update_buttons() -> void:
	var why: String = block_reason()
	_save.text = tr("Save as profile") if mode == "use" else tr("Save")
	_save.disabled = not why.is_empty()
	_save.tooltip_text = why
	_revert.visible = mode == "profile"
	_revert.disabled = not is_dirty()


func _submit() -> void:
	if block_reason().is_empty():
		save_pressed.emit()
