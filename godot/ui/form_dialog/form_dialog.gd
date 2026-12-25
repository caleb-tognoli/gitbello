class_name FormDialog
extends ConfirmationDialog
## A small form in a dialog (new branch, rename, tag, upstream): text lines,
## check boxes, choices, colours and a multi-line text, checked by `validator`
## as the user types. Enter in a line submits when the form is valid.
## Labels sit in a column left of their fields; notes added before the first
## field introduce the form, later ones are hints under the field above.
## `set_menu` joins a ▾ to OK with other ways to submit (a split button).
## The buttons sit on the right, Cancel then OK; a second answer
## (`set_alternative`, Discard) sits apart at the left end.
## Delete forms list what goes as item rows (`add_item`): a check box, an
## icon, the name in a chip and short facts coloured by tone.
## A question (`add_subject`) names what it acts on the same way, without the
## check box, with at most one dim line (`add_note`) under it.

## The user changed field `key` (code setting a value does not count).
signal field_changed(key: String)

const THEME_TYPE: StringName = &"FormDialog"
## The look of an item row's facts (the merge dialog's badges).
const BADGE: StringName = &"SummaryBadge"

## `func(values: Dictionary) -> String`: what is wrong, or "" when valid.
## While something is wrong OK is disabled, with the reason as its tooltip.
var validator: Callable = Callable()
## Async forms keep the window open to show progress and errors.
var hide_on_submit: bool = true

var _fields: Dictionary[String, Control] = {}
var _ref_names: Array[String] = []
## The window kept above the main one (`OwnedWindow`) that opened the form.
var _opened_from: Window = null
## Secret lines (`add_secret`): their values keep their spaces.
var _secrets: Array[String] = []
## Folder fields' `on_pick` (see `add_folder`).
var _pickers: Dictionary[String, Callable] = {}
## Folder fields' folder buttons.
var _browse: Dictionary[String, Button] = {}
## What is wrong with the values, or "" (see `validator`).
var _error: String = ""
## `func(values: Dictionary) -> void`, called with the submitted values.
var _on_submit: Callable = Callable()
## The ▾ joined to OK (see `set_menu`), what its entries run and their labels.
## Built on first use (`_build_menu`), not with the script: a scene that
## inherits this one swaps the script before it enters the tree, and nodes
## made with the first script would be left over.
var _menu_button: Button = null
var _menu: ActionMenu = null
var _menu_entries: Array = []
var _menu_runs: Array[Callable] = []
var _menu_labels: PackedStringArray = PackedStringArray()
## OK and the ▾, joined.
var _split: HBoxContainer = null
## The least width (the theme's `width`, or `narrow_width` after `narrow`).
var _width: int = 0
## Scrolling lists (see `add_list`).
var _lists: Array[ScrollContainer] = []
## Item rows' facts (see `add_item`), and the fields the user changed.
var _facts: Dictionary[String, HBoxContainer] = {}
var _touched: Dictionary[String, bool] = {}
## The second answer at the left end (see `set_alternative`) and what it runs.
var _alternative: Button = null
var _on_alternative: Callable = Callable()

@onready var _intro: VBoxContainer = %Intro
@onready var _box: GridContainer = %Fields


func _ready() -> void:
	visibility_changed.connect(_return_focus)
	get_ok_button().theme_type_variation = &"PrimaryButton"
	confirmed.connect(_submit)
	_build_menu()
	add_child(_menu)
	_alternative = add_button("", false, &"alternative")
	_alternative.hide()
	custom_action.connect(_on_custom_action)
	_arrange_buttons()
	# Height the dialog gains goes to a list's row (see `add_list`).
	_box.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_menu_button.hide()
	_apply_theme()


func _build_menu() -> void:
	if _menu != null:
		return
	_menu = ActionMenu.new()
	_menu_button = Button.new()
	_menu_button.icon = AppTheme.ARROW_DOWN
	_menu_button.flat = false
	_menu_button.theme_type_variation = &"SplitMenuButton"
	_menu_button.tooltip_text = "More options"
	_menu_button.pressed.connect(_open_menu)
	_split = HBoxContainer.new()


## Right-aligns the buttons, Cancel then OK, with the ▾ joined to OK.
func _arrange_buttons() -> void:
	var ok: Button = get_ok_button()
	_split.add_theme_constant_override(&"separation", 0)
	ok.add_sibling(_split)
	ok.reparent(_split, false)
	_split.add_child(_menu_button)
	align_right(self, _split)


## Arranges `dialog`'s buttons as every dialog in the app has them, on every
## platform: other answers (`add_button` ones: Discard, Leave them) apart at
## the left end, then Cancel and `ok` (the OK button or what holds it) on the
## right.
static func align_right(dialog: ConfirmationDialog, ok: Control) -> void:
	var row: HBoxContainer = ok.get_parent() as HBoxContainer
	var cancel: Button = dialog.get_cancel_button()
	# Our own spacer pushes Cancel and OK right: the dialog shows and hides
	# its spacers with the buttons they came with, so they stop expanding and
	# go beside ours, where their gaps are taken from it.
	var push: Control = null
	var others: Array[Node] = []
	var spacers: Array[Control] = []
	for child: Node in row.get_children(true):
		if child.has_meta(&"push"):
			push = child as Control
		elif child.get_class() == "Control":
			spacers.append(child as Control)
		elif child != cancel and child != ok:
			others.append(child)
	if push == null:
		push = Control.new()
		push.set_meta(&"push", true)
		push.mouse_filter = Control.MOUSE_FILTER_IGNORE
		row.add_child(push)
	push.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var order: Array[Node] = others.duplicate()
	for spacer: Control in spacers:
		spacer.size_flags_horizontal = Control.SIZE_FILL
		order.append(spacer)
	order.append(push)
	order.append(cancel)
	order.append(ok)
	for i: int in order.size():
		row.move_child(order[i], i)


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_apply_theme()


## Clears the form and sets what it is for. `on_submit` receives the values.
func begin(title_text: String, ok_text: String, on_submit: Callable) -> void:
	title = tr(title_text)
	ok_button_text = tr(ok_text)
	cancel_button_text = tr("Cancel")
	get_ok_button().theme_type_variation = &"PrimaryButton"
	get_ok_button().icon = null
	_alternative.hide()
	_on_alternative = Callable()
	_on_submit = on_submit
	validator = Callable()
	for parent: Node in [_intro, _box]:
		for child: Node in parent.get_children():
			parent.remove_child(child)
			child.queue_free()
	# A form without labels (`_fit_label_column`) left one column: hiding a
	# field before `open` must hide its label too (`set_field_visible`).
	_box.columns = 2
	_intro.hide()
	_fields.clear()
	_ref_names.clear()
	_secrets.clear()
	_pickers.clear()
	_browse.clear()
	_lists.clear()
	_facts.clear()
	_touched.clear()
	_error = ""
	_width = get_theme_constant(&"width", THEME_TYPE)
	set_menu([])


## A one-line text field. `ref_name` turns typed spaces into dashes.
func add_line(key: String, label: String, value: String = "", ref_name: bool = false,
		placeholder: String = "") -> LineEdit:
	_add_label(tr(label))
	var line: LineEdit = LineEdit.new()
	line.text = value
	line.placeholder_text = tr(placeholder)
	line.text_changed.connect(_on_line_changed.bind(line))
	line.text_submitted.connect(func(_text: String) -> void: submit())
	line.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_box.add_child(line)
	_fields[key] = line
	if ref_name:
		_ref_names.append(key)
	return line


## A secret line (a password or passphrase): typing shows as dots until the
## eye button at the field's right end shows it. Its value is the text as
## typed, spaces kept (`values` strips other lines).
func add_secret(key: String, label: String) -> LineEdit:
	var line: LineEdit = add_line(key, label)
	line.secret = true
	line.virtual_keyboard_type = LineEdit.KEYBOARD_TYPE_PASSWORD
	# The eye takes the room the line keeps for its right icon.
	line.right_icon = AppTheme.icon(&"GuiVisibilityVisible")
	var eye: Button = Button.new()
	eye.name = "Reveal"
	eye.flat = true
	eye.focus_mode = Control.FOCUS_NONE
	eye.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	eye.tooltip_text = tr("Show typing")
	eye.set_anchors_and_offsets_preset(Control.PRESET_RIGHT_WIDE)
	eye.offset_left = -float(line.right_icon.get_width() + get_theme_constant(&"separation", THEME_TYPE) * 2)
	eye.pressed.connect(func() -> void:
		line.secret = not line.secret
		line.right_icon = AppTheme.icon(&"GuiVisibilityVisible" if line.secret else &"GuiVisibilityHidden")
		eye.tooltip_text = tr("Show typing") if line.secret else tr("Hide typing"))
	line.add_child(eye)
	_secrets.append(key)
	return line


## A folder path: a line with a button that picks a folder in the system's
## dialog. `on_pick` (`func(dir: String) -> String`) turns the picked folder
## into the line's text; without it the line takes the folder itself.
func add_folder(key: String, label: String, value: String = "", placeholder: String = "",
		on_pick: Callable = Callable()) -> LineEdit:
	var line: LineEdit = add_line(key, label, value, false, placeholder)
	_box.remove_child(line)
	var row: HBoxContainer = HBoxContainer.new()
	row.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(line)
	var browse: Button = Button.new()
	browse.icon = AppTheme.icon(&"Folder")
	browse.tooltip_text = tr("Choose a folder")
	browse.focus_mode = Control.FOCUS_NONE
	browse.pressed.connect(browse_folder.bind(key))
	row.add_child(browse)
	_box.add_child(row)
	_browse[key] = browse
	if on_pick.is_valid():
		_pickers[key] = on_pick
	return line


## Whether folder field `key` has its folder button: not for a folder on an
## SSH host, which the system's dialog can't show.
func set_browsable(key: String, on: bool) -> void:
	_browse[key].visible = on


## Any control as a field, with a label (empty for none): at its top, or
## centred on a control of `one_line`.
func add_control(key: String, label: String, control: Control, one_line: bool = false) -> Control:
	_add_label(label, not one_line)
	control.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_box.add_child(control)
	_fields[key] = control
	return control


## `rows` (a container of rows) as a field that scrolls: as tall as its rows
## until the dialog would outgrow the window, then it scrolls; it takes the
## height the dialog gains when resized. Call `fit` after its rows change.
func add_list(key: String, label: String, rows: Control) -> ScrollContainer:
	var scroll: ScrollContainer = ScrollContainer.new()
	scroll.theme_type_variation = &"FormList"
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	rows.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.add_child(rows)
	add_control(key, label, scroll)
	_lists.append(scroll)
	return scroll


## Sizes the lists to their rows (see `add_list`) and the dialog to its
## fields, after fields changed, and centres it again: it may have grown.
func fit() -> void:
	_fit_label_column()
	_fit_lists()
	_shrink_to_content()
	if visible:
		move_to_center()


## Gives each shown list the height of its rows, sharing what the window has
## left after the rest of the dialog; a list never gets less than a few rows.
func _fit_lists() -> void:
	var shown: Array[ScrollContainer] = []
	for scroll: ScrollContainer in _lists:
		scroll.custom_minimum_size.y = 0.0
		if scroll.visible:
			shown.append(scroll)
	if shown.is_empty():
		return
	var room: float = get_tree().root.get_visible_rect().size.y \
			- float(get_theme_constant(&"window_margin", THEME_TYPE)) - get_contents_minimum_size().y
	var share: float = room / shown.size()
	for scroll: ScrollContainer in shown:
		var rows: Control = scroll.get_child(0) as Control
		var frame: float = scroll.get_theme_stylebox(&"panel").get_minimum_size().y
		var full: float = rows.get_combined_minimum_size().y + frame
		var max_rows: int = int(scroll.get_meta(&"max_rows", 0))
		if max_rows > 0 and rows.get_child_count() > max_rows:
			var row_height: float = (rows.get_child(-1) as Control).get_combined_minimum_size().y \
					+ float(rows.get_theme_constant(&"separation"))
			full = minf(full, frame + row_height * (max_rows + 0.5))
		var least: float = minf(full, frame + float(get_theme_constant(&"icon_size", THEME_TYPE) * 6))
		scroll.custom_minimum_size.y = clampf(share, least, full)


## Other ways to submit, in a ▾ joined to OK: `{label, run, icon, disabled,
## tooltip}` entries; `run` gets the values like `on_submit`, a disabled
## entry shows its tooltip after the label. An empty list hides it.
func set_menu(entries: Array) -> void:
	_menu_runs.clear()
	_menu_labels.clear()
	_menu_entries.clear()
	for entry: Dictionary in entries:
		var label: String = String(entry["label"])
		var disabled: bool = bool(entry.get("disabled", false))
		var tooltip: String = tr(String(entry.get("tooltip", "")))
		var shown: String = "%s  ·  %s" % [tr(label), tooltip] if disabled and not tooltip.is_empty() else tr(label)
		_menu_entries.append(ActionMenu.item(shown, _on_menu_id.bind(_menu_runs.size()),
			StringName(entry.get("icon", &"")), disabled, tooltip))
		_menu_runs.append(entry["run"])
		_menu_labels.append(label)
	_build_menu()
	_menu.fill(_menu_entries)
	_menu_button.visible = not entries.is_empty()
	get_ok_button().theme_type_variation = &"SplitPrimaryButton" if not entries.is_empty() else &"PrimaryButton"


## The icon before OK's text (until the next `begin`).
func set_ok_icon(icon: Texture2D) -> void:
	get_ok_button().icon = icon


## The ▾ joined to OK (for tests).
func menu_button() -> Button:
	_build_menu()
	return _menu_button


## Labels of the ▾ entries (for tests).
func menu_labels() -> PackedStringArray:
	return _menu_labels.duplicate()


## Runs the ▾ entry labelled `label`, as a click would. Returns whether it ran.
func press_menu(label: String) -> bool:
	for i: int in _menu_labels.size():
		if _menu_labels[i] == label and not _menu.is_item_disabled(i):
			_on_menu_id(i)
			return true
	return false


## The ▾ entries' menu (for tests and screenshots).
func entries_menu() -> ActionMenu:
	_build_menu()
	return _menu


func _open_menu() -> void:
	_menu.fill(_menu_entries)
	var rect: Rect2 = _menu_button.get_global_rect()
	var below: Vector2 = Vector2(rect.position.x, rect.end.y) * get_content_scale_factor()
	_menu.open_at(Vector2(position) + below)


## Checks the values again (after the form's state changed from outside).
func revalidate() -> void:
	_validate()


func _on_menu_id(id: int) -> void:
	if id < 0 or id >= _menu_runs.size() or not _validate():
		return
	var run: Callable = _menu_runs[id]
	var current: Dictionary = values()
	hide()
	run.call(current)


## Makes OK the red button of a delete or discard (until the next `begin`),
## with the delete icon unless `set_ok_icon` gave it another.
func make_destructive() -> void:
	get_ok_button().theme_type_variation = &"DangerButton"
	if get_ok_button().icon == null:
		get_ok_button().icon = AppTheme.icon(&"Remove")


## A second answer, apart at the left end (until the next `begin`): `run`
## runs when it is pressed and the dialog closes. `danger` makes it red
## (Discard).
func set_alternative(text: String, run: Callable, danger: bool = false) -> Button:
	_alternative.text = tr(text)
	_alternative.theme_type_variation = &"DangerButton" if danger else &""
	_on_alternative = run
	_alternative.show()
	return _alternative


## The texts of the shown buttons, left to right (for tests and
## screenshots).
func button_texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for node: Node in get_cancel_button().get_parent().find_children("*", "Button", true, false):
		var button: Button = node as Button
		if button.visible and not button.text.is_empty():
			out.append(button.text)
	return out


## The answer set with `set_alternative` (for tests).
func alternative_button() -> Button:
	return _alternative


func _on_custom_action(action: StringName) -> void:
	if action != &"alternative":
		return
	var run: Callable = _on_alternative
	hide()
	if run.is_valid():
		run.call()


## What a question shows, one line per subject row (its chips, words and
## facts) and dim line, for tests and screenshots.
func question_text() -> String:
	var lines: PackedStringArray = PackedStringArray()
	for parent: Node in [_intro, _box]:
		for child: Node in parent.get_children():
			if child.has_meta(&"subject"):
				lines.append(String(child.get_meta(&"subject")))
			elif child is Label and (child as Label).theme_type_variation == &"DimLabel" and child.visible:
				lines.append((child as Label).text)
	return "\n".join(lines)


## Shows or hides field `key` with its label. The dialog keeps its width;
## only its height follows.
func set_field_visible(key: String, shown: bool) -> void:
	var node: Control = _fields.get(key)
	while node != null and node.get_parent() != _box:
		node = node.get_parent() as Control
	if node == null or node.visible == shown:
		return
	node.visible = shown
	var index: int = node.get_index()
	if index > 0 and _box.columns == 2:
		(_box.get_child(index - 1) as Control).visible = shown
	_fit_lists()
	_shrink_to_content()


## Sets the label of field `key` (empty for none).
func set_field_label(key: String, text: String) -> void:
	var node: Control = _fields.get(key)
	while node != null and node.get_parent() != _box:
		node = node.get_parent() as Control
	if node != null and node.get_index() > 0 and _box.columns == 2:
		(_box.get_child(node.get_index() - 1) as Label).text = tr(text)


## Sets folder field `key` from `dir`, as if picked in the dialog.
func pick_folder(key: String, dir: String) -> void:
	var line: LineEdit = _fields.get(key) as LineEdit
	if line == null:
		return
	line.text = String(_pickers[key].call(dir)) if _pickers.has(key) else dir
	line.caret_column = line.text.length()
	_validate()


## Opens the system's folder dialog for folder field `key` (see `add_folder`).
func browse_folder(key: String) -> void:
	var dialog: FileDialog = FileDialog.new()
	dialog.use_native_dialog = true
	dialog.access = FileDialog.ACCESS_FILESYSTEM
	dialog.file_mode = FileDialog.FILE_MODE_OPEN_DIR
	dialog.title = tr("Choose a folder")
	# Start at the nearest folder of the path typed so far that exists.
	var dir: String = (_fields[key] as LineEdit).text.strip_edges()
	while not dir.is_empty() and not DirAccess.dir_exists_absolute(dir) and dir.get_base_dir() != dir:
		dir = dir.get_base_dir()
	if not dir.is_empty() and DirAccess.dir_exists_absolute(dir):
		dialog.current_dir = dir
	dialog.dir_selected.connect(func(path: String) -> void: pick_folder(key, path))
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible:
			dialog.queue_free())
	add_child(dialog)
	dialog.popup_centered_ratio(0.6)


## A row naming one thing the form acts on: a check box, `icon`, `text` in a
## chip and `facts` at the right end as badges (`{text, tone, tip, icon}`;
## tone `&"warning"`, `&"success"`, `&"error"` or `&""` for neutral; `{text,
## busy: true}` is a spinner while a check runs). A `fixed` row is always ticked
## (what the form is about); others are field `key`. `indent` puts the row
## under the one above (a part of it). Clicking anywhere on it toggles it.
## `rename_key` (unless "") makes the chip a name the user can change:
## clicking it turns it into a line, field `rename_key`. `lead` (unless "")
## comes before the icon: what the row does when it is not a delete ("Keep
## as"). `code` (unless "") is a file's status code (`M`, `A`, `D`, `R`, …):
## the icon takes that status's colour, as in the file lists.
func add_item(key: String, icon: StringName, text: String, value: bool = true, fixed: bool = false,
		facts: Array = [], indent: bool = false, tooltip: String = "", rename_key: String = "",
		lead: String = "", code: String = "") -> CheckBox:
	var row: HBoxContainer = _item_row(key, icon, text, value, fixed, facts, indent, tooltip, rename_key, lead,
			code)
	_add_label("")
	_box.add_child(row)
	return row.get_meta(&"check") as CheckBox


## A row like `add_item`'s for something the form also does ("Shelve
## changes"): its text reads as a label, not as a name in a chip.
func add_option(key: String, icon: StringName, text: String, value: bool = true, facts: Array = [],
		indent: bool = false, tooltip: String = "") -> CheckBox:
	var row: HBoxContainer = _item_row(key, icon, text, value, false, facts, indent, tooltip, "", "", "", false)
	_add_label("")
	_box.add_child(row)
	return row.get_meta(&"check") as CheckBox


## A row like `add_item`'s without a check box: something a confirmation
## names that cannot be left out (nothing there to tick).
func add_plain_item(icon: StringName, text: String, facts: Array = [], tooltip: String = "") -> void:
	var row: HBoxContainer = _item_row("", icon, text, true, true, facts, false, tooltip)
	(row.get_meta(&"check") as CheckBox).visible = false
	_add_label("")
	_box.add_child(row)


## What a question acts on: `icon`, `text` in a chip and, with `link`, a dim
## word and `other` in a second chip ("feature → origin", "topic into
## main"), then `facts` as badges (see `add_item`). `code` tints the icon
## as a file's status does. No check box: a question has nothing to tick.
func add_subject(icon: StringName, text: String, facts: Array = [], link: String = "", other: String = "",
		tooltip: String = "", code: String = "") -> HBoxContainer:
	var row: HBoxContainer = HBoxContainer.new()
	row.tooltip_text = tooltip
	# The facts end at the dialog's right edge, under OK.
	row.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var icon_rect: TextureRect = _icon(icon)
	if FileRowPainter.CODE_COLORS.has(code):
		icon_rect.modulate = get_theme_color(FileRowPainter.CODE_COLORS[code], FileRowPainter.THEME_TYPE)
	row.add_child(icon_rect)
	row.add_child(_name_chip(text))
	var shown: String = text
	if not link.is_empty():
		var word: Label = Label.new()
		word.text = tr(link)
		word.theme_type_variation = &"DimLabel"
		row.add_child(word)
		row.add_child(_name_chip(other))
		shown += " %s %s" % [word.text, other]
	var spacer: Control = Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	spacer.custom_minimum_size.x = float(get_theme_constant(&"separation", THEME_TYPE) * 2)
	spacer.mouse_filter = Control.MOUSE_FILTER_PASS
	row.add_child(spacer)
	var facts_box: HBoxContainer = HBoxContainer.new()
	facts_box.mouse_filter = Control.MOUSE_FILTER_PASS
	facts_box.add_theme_constant_override(&"separation", get_theme_constant(&"gap", BADGE))
	row.add_child(facts_box)
	_show_facts(facts_box, facts)
	for fact: Dictionary in facts:
		shown += " · " + String(fact["text"])
	row.set_meta(&"subject", shown)
	_add_label("")
	_box.add_child(row)
	return row


## A name in a chip, as item rows and subjects show it.
func _name_chip(text: String) -> PanelContainer:
	var chip: PanelContainer = PanelContainer.new()
	chip.theme_type_variation = &"RefChip"
	chip.mouse_filter = Control.MOUSE_FILTER_PASS
	var label: Label = Label.new()
	label.text = text
	chip.add_child(label)
	return chip


## Item rows (`{icon, text, facts, tooltip, code, plain}`, see `add_item`; `plain`
## leaves out the check box, as `add_plain_item`) in a list that
## scrolls past `max_rows` rows, or sooner when the window is short:
## everything a delete form acts on when that can be many things. A row with
## a `key` can be ticked (field `key`, ticked when its `value` is true);
## the others are fixed. A `{heading, detail}` row names the ones after it
## (a repository, then its worktree in dim text).
func add_items(items: Array, max_rows: int = 10) -> ScrollContainer:
	var rows: VBoxContainer = VBoxContainer.new()
	for item: Dictionary in items:
		if item.has("heading"):
			rows.add_child(_heading_row(String(item["heading"]), String(item.get("detail", ""))))
			continue
		var key: String = String(item.get("key", ""))
		rows.add_child(_item_row(key, StringName(item.get("icon", &"")), String(item["text"]),
				bool(item.get("value", true)), key.is_empty(), item.get("facts", []), false,
				String(item.get("tooltip", "")), "", "", String(item.get("code", ""))))
		if bool(item.get("plain", false)):
			(rows.get_child(-1).get_meta(&"check") as CheckBox).visible = false
	var scroll: ScrollContainer = add_list("items", "", rows)
	scroll.set_meta(&"max_rows", max_rows)
	return scroll


## `text` in bold and `detail` dim after it: a heading in a list of items.
func _heading_row(text: String, detail: String) -> HBoxContainer:
	var row: HBoxContainer = HBoxContainer.new()
	var name_label: Label = Label.new()
	name_label.text = text
	name_label.theme_type_variation = &"FormHeading"
	row.add_child(name_label)
	var detail_label: Label = Label.new()
	detail_label.text = detail
	detail_label.theme_type_variation = &"DimLabel"
	row.add_child(detail_label)
	row.set_meta(&"heading", "%s %s" % [text, detail])
	return row


## The headings in the lists of items (`add_items`), in order, for tests and
## screenshots.
func item_headings() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for scroll: ScrollContainer in _lists:
		for row: Node in scroll.get_child(0).get_children():
			if row.has_meta(&"heading"):
				out.append(String(row.get_meta(&"heading")))
	return out


## The names in the item rows' chips (`add_item`, `add_items`), in order,
## for tests and screenshots.
func item_texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	_collect_item_texts(_box, out)
	return out


func _collect_item_texts(node: Node, out: PackedStringArray) -> void:
	for child: Node in node.get_children():
		if child.has_meta(&"check"):
			out.append((child.get_meta(&"check") as CheckBox).accessibility_name)
		else:
			_collect_item_texts(child, out)


## The tint of each item row's icon (`add_item`, `add_items`), in order, for
## tests and screenshots: white when the row has no status code.
func item_icon_colors() -> Array[Color]:
	var out: Array[Color] = []
	_collect_item_icon_colors(_box, out)
	return out


func _collect_item_icon_colors(node: Node, out: Array[Color]) -> void:
	for child: Node in node.get_children():
		if child.has_meta(&"icon"):
			out.append((child.get_meta(&"icon") as TextureRect).modulate)
		else:
			_collect_item_icon_colors(child, out)


func _item_row(key: String, icon: StringName, text: String, value: bool, fixed: bool,
		facts: Array, indent: bool, tooltip: String, rename_key: String = "", lead: String = "",
		code: String = "", chip_shown: bool = true) -> HBoxContainer:
	var row: HBoxContainer = HBoxContainer.new()
	row.tooltip_text = tooltip
	var check: CheckBox = CheckBox.new()
	check.button_pressed = value or fixed
	check.disabled = fixed
	# The row takes every click: a box that took them too would toggle twice
	# (the row on press, the box on release). Space still toggles it.
	check.mouse_filter = Control.MOUSE_FILTER_IGNORE
	# The chip shows the name; screen readers and tests read it here.
	check.accessibility_name = text
	if indent:
		row.add_child(_check_gap())
	row.add_child(check)
	if not lead.is_empty():
		var lead_label: Label = Label.new()
		lead_label.text = lead
		row.add_child(lead_label)
	var icon_rect: TextureRect = _icon(icon)
	if FileRowPainter.CODE_COLORS.has(code):
		icon_rect.modulate = get_theme_color(FileRowPainter.CODE_COLORS[code], FileRowPainter.THEME_TYPE)
	row.add_child(icon_rect)
	row.set_meta(&"icon", icon_rect)
	var chip: PanelContainer = PanelContainer.new()
	chip.theme_type_variation = &"RefChip"
	if not chip_shown:
		chip.add_theme_stylebox_override(&"panel", StyleBoxEmpty.new())
	chip.mouse_filter = Control.MOUSE_FILTER_PASS
	var chip_row: HBoxContainer = HBoxContainer.new()
	chip_row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	chip.add_child(chip_row)
	var name_label: Label = Label.new()
	name_label.text = text
	chip_row.add_child(name_label)
	if not rename_key.is_empty():
		chip_row.add_child(_icon(&"Rename", &"DimLabel"))
	row.add_child(chip)
	if not rename_key.is_empty():
		_add_rename(row, chip, name_label, rename_key)
	var spacer: Control = Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	spacer.custom_minimum_size.x = float(get_theme_constant(&"separation", THEME_TYPE) * 2)
	spacer.mouse_filter = Control.MOUSE_FILTER_PASS
	row.add_child(spacer)
	var facts_box: HBoxContainer = HBoxContainer.new()
	facts_box.mouse_filter = Control.MOUSE_FILTER_PASS
	facts_box.add_theme_constant_override(&"separation", get_theme_constant(&"gap", BADGE))
	row.add_child(facts_box)
	_show_facts(facts_box, facts)
	row.gui_input.connect(func(event: InputEvent) -> void:
		var click: InputEventMouseButton = event as InputEventMouseButton
		if click != null and click.pressed and click.button_index == MOUSE_BUTTON_LEFT and not check.disabled:
			check.button_pressed = not check.button_pressed
			row.accept_event())
	if not fixed:
		check.toggled.connect(func(_on: bool) -> void:
			_touched[key] = true
			_touch(key))
	row.set_meta(&"check", check)
	if not key.is_empty():
		_fields[key] = check
		_facts[key] = facts_box
	return row


## Replaces the facts of item `key` (see `add_item`).
func set_item_facts(key: String, facts: Array) -> void:
	var facts_box: HBoxContainer = _facts.get(key)
	if facts_box != null:
		_show_facts(facts_box, facts)


## The texts of item `key`'s facts (for tests and screenshots).
func item_facts(key: String) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	var facts_box: HBoxContainer = _facts.get(key)
	if facts_box != null:
		for child: Node in facts_box.get_children():
			if child.has_meta(&"text") and not child.is_queued_for_deletion():
				out.append(String(child.get_meta(&"text")))
	return out


## Ticks item `key` or not, as code: unless the user already changed it.
func suggest_item(key: String, value: bool) -> void:
	var check: CheckBox = _fields.get(key) as CheckBox
	if check != null and not _touched.has(key) and check.button_pressed != value:
		check.set_pressed_no_signal(value)
		field_changed.emit(key)
		_validate()


## Whether the user changed field `key`.
func touched(key: String) -> bool:
	return _touched.has(key)


func _show_facts(facts_box: HBoxContainer, facts: Array) -> void:
	for child: Node in facts_box.get_children():
		facts_box.remove_child(child)
		child.queue_free()
	for fact: Dictionary in facts:
		_add_fact(facts_box, String(fact["text"]), StringName(fact.get("tone", &"")), String(fact.get("tip", "")),
				StringName(fact.get("icon", &"")), bool(fact.get("busy", false)))


## A chip whose name turns into line `key` when clicked (see `add_item`).
func _add_rename(row: HBoxContainer, chip: PanelContainer, name_label: Label, key: String) -> void:
	var line: LineEdit = LineEdit.new()
	line.text = name_label.text
	line.hide()
	line.expand_to_text_length = true
	row.add_child(line)
	chip.mouse_default_cursor_shape = Control.CURSOR_IBEAM
	chip.tooltip_text = tr("Rename")
	chip.gui_input.connect(func(event: InputEvent) -> void:
		var click: InputEventMouseButton = event as InputEventMouseButton
		if click != null and click.pressed and click.button_index == MOUSE_BUTTON_LEFT:
			chip.hide()
			line.show()
			line.grab_focus()
			line.select_all()
			chip.accept_event())
	line.text_changed.connect(func(text: String) -> void:
		name_label.text = text
		_on_line_changed(text, line))
	line.text_submitted.connect(func(_text: String) -> void: submit())
	_fields[key] = line
	_ref_names.append(key)


## A dim line with `icon`: what else happens ("Switches to main").
func add_aside(icon: StringName, text: String) -> Label:
	var row: HBoxContainer = HBoxContainer.new()
	row.add_child(_check_gap())
	row.add_child(_icon(icon, &"DimLabel"))
	var label: Label = Label.new()
	label.text = text
	label.theme_type_variation = &"DimLabel"
	row.add_child(label)
	_add_label("")
	_box.add_child(row)
	return label


## Check boxes side by side, each with an icon: options that apply to every
## item above (`{key, icon, label, value}`).
func add_toggles(entries: Array) -> void:
	var row: HBoxContainer = HBoxContainer.new()
	row.add_theme_constant_override(&"separation", get_theme_constant(&"separation", THEME_TYPE) * 2)
	for entry: Dictionary in entries:
		var key: String = String(entry["key"])
		var check: CheckBox = CheckBox.new()
		check.text = tr(String(entry["label"]))
		check.icon = AppTheme.icon(StringName(entry["icon"]))
		# The tick shows it is on; the icon keeps the text's colour.
		for state: StringName in [&"icon_pressed_color", &"icon_hover_pressed_color", &"icon_focus_color"]:
			check.add_theme_color_override(state, check.get_theme_color(&"icon_normal_color", &"CheckBox"))
		check.button_pressed = bool(entry.get("value", true))
		check.toggled.connect(func(_on: bool) -> void: _touch(key))
		row.add_child(check)
		_fields[key] = check
	_add_label("")
	_box.add_child(row)


## Keeps the dialog as narrow as its rows (until the next `begin`).
func narrow() -> void:
	_width = get_theme_constant(&"narrow_width", THEME_TYPE)


## Makes the dialog wider, for long values such as a host key's fingerprint
## (until the next `begin`).
func wide() -> void:
	_width = get_theme_constant(&"wide_width", THEME_TYPE)


## Space as wide as an item row's check box, to line up under its icon.
func _check_gap() -> Control:
	var gap: Control = Control.new()
	gap.custom_minimum_size.x = float(get_theme_icon(&"checked", &"CheckBox").get_width()
			+ get_theme_constant(&"separation", &"HBoxContainer"))
	return gap


## One fact at the end of an item row: a badge tinted by `tone` with
## `icon` (else the tone's: a warning sign or a tick) and `tip` (unless "")
## as its tooltip; or, `busy`, a turning spinner and a dim `text` while a
## check runs (no badge).
func _add_fact(row: BoxContainer, text: String, tone: StringName, tip: String = "",
		icon: StringName = &"", busy: bool = false) -> void:
	if busy:
		row.add_child(_busy(text))
		return
	var badge_tone: StringName = tone if not tone.is_empty() else &"neutral"
	var badge: PanelContainer = PanelContainer.new()
	badge.add_theme_stylebox_override(&"panel", get_theme_stylebox(badge_tone, BADGE))
	badge.set_meta(&"text", text)
	badge.tooltip_text = tip
	badge.mouse_filter = Control.MOUSE_FILTER_PASS
	badge.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var color: Color = get_theme_color(StringName(String(badge_tone) + "_color"), BADGE)
	var line: HBoxContainer = HBoxContainer.new()
	line.add_theme_constant_override(&"separation", get_theme_constant(&"separation", BADGE))
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if icon.is_empty():
		icon = &"StatusSuccess" if tone == &"success" else &"StatusWarning" if tone in [&"warning", &"error"] else &""
	if not icon.is_empty():
		var side: float = float(get_theme_constant(&"icon_size", BADGE))
		var rect: TextureRect = TextureRect.new()
		rect.texture = AppTheme.tintable_icon(icon)
		rect.modulate = color
		rect.custom_minimum_size = Vector2(side, side)
		rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		rect.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
		line.add_child(rect)
	var label: Label = Label.new()
	label.text = text
	label.add_theme_color_override(&"font_color", color)
	label.add_theme_font_size_override(&"font_size", get_theme_font_size(&"font_size", BADGE))
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	line.add_child(label)
	badge.add_child(line)
	row.add_child(badge)


## The loading spinner and a dim `text`, while a check runs.
func _busy(text: String) -> HBoxContainer:
	var busy: HBoxContainer = HBoxContainer.new()
	busy.set_meta(&"text", text)
	busy.mouse_filter = Control.MOUSE_FILTER_IGNORE
	busy.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	busy.add_theme_constant_override(&"separation", get_theme_constant(&"separation", BADGE) + 2)
	busy.add_child(LoadingSpinner.new())
	var label: Label = Label.new()
	label.text = text
	label.theme_type_variation = &"DimLabel"
	busy.add_child(label)
	return busy


## An icon sized for a form line, tinted with `color` of `type` (unless "").
func _icon(icon: StringName, type: StringName = &"", color: StringName = &"font_color") -> TextureRect:
	var rect: TextureRect = TextureRect.new()
	var side: float = float(get_theme_constant(&"icon_size", THEME_TYPE))
	rect.texture = AppTheme.icon(icon)
	rect.custom_minimum_size = Vector2(side, side)
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	rect.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	rect.mouse_filter = Control.MOUSE_FILTER_PASS
	if not type.is_empty():
		rect.modulate = get_theme_color(color, type)
	return rect


func add_check(key: String, label: String, value: bool = false) -> CheckBox:
	var check: CheckBox = CheckBox.new()
	check.text = tr(label)
	check.button_pressed = value
	check.toggled.connect(func(_on: bool) -> void: _touch(key))
	_add_label("")
	_box.add_child(check)
	_fields[key] = check
	return check


## A drop-down; its value is the chosen option's text.
func add_choice(key: String, label: String, options: PackedStringArray, selected: int = 0) -> OptionButton:
	_add_label(tr(label))
	var choice: OptionButton = OptionButton.new()
	for option: String in options:
		choice.add_item(option)
	choice.selected = clampi(selected, -1, options.size() - 1)
	choice.item_selected.connect(func(_index: int) -> void: _touch(key))
	choice.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_box.add_child(choice)
	_fields[key] = choice
	return choice


func add_text(key: String, label: String, value: String = "", placeholder: String = "") -> TextEdit:
	_add_label(tr(label), true)
	var text: TextEdit = TextEdit.new()
	text.text = value
	text.placeholder_text = tr(placeholder)
	text.custom_minimum_size.y = float(get_theme_constant(&"text_height", THEME_TYPE))
	text.text_changed.connect(_touch.bind(key))
	text.gui_input.connect(_on_text_input.bind(text))
	text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_box.add_child(text)
	_fields[key] = text
	return text


## Ctrl+Enter in a text field submits the form, as in the commit box.
func _on_text_input(event: InputEvent, text: TextEdit) -> void:
	var key: InputEventKey = event as InputEventKey
	if key != null and key.pressed and key.is_command_or_control_pressed() 			and key.keycode in [KEY_ENTER, KEY_KP_ENTER]:
		text.accept_event()
		submit()


## A colour: swatches for `presets` and a picker for any other. Its value is
## `#rrggbb`.
func add_color(key: String, label: String, value: Color, presets: Array[Color] = []) -> ColorPickerButton:
	_add_label(tr(label))
	var row: HBoxContainer = HBoxContainer.new()
	row.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var picker: ColorPickerButton = ColorPickerButton.new()
	picker.color = value
	picker.edit_alpha = false
	picker.custom_minimum_size = Vector2(56, 0)
	var swatches: Array[Button] = []
	var group: ButtonGroup = ButtonGroup.new()
	group.allow_unpress = true
	# The swatch of the picked colour shows pressed.
	var show_picked: Callable = func() -> void:
		for i: int in swatches.size():
			swatches[i].set_pressed_no_signal(presets[i].is_equal_approx(picker.color))
	picker.color_changed.connect(func(_color: Color) -> void:
		show_picked.call()
		_touch(key))
	for preset: Color in presets:
		var swatch: Button = Button.new()
		swatch.icon = AppTheme.swatch(preset)
		swatch.theme_type_variation = &"ToolbarButton"
		swatch.toggle_mode = true
		swatch.button_group = group
		swatch.tooltip_text = "#" + preset.to_html(false)
		swatch.pressed.connect(func() -> void:
			picker.color = preset
			show_picked.call()
			_touch(key))
		swatches.append(swatch)
		row.add_child(swatch)
	show_picked.call()
	row.add_child(picker)
	_box.add_child(row)
	_fields[key] = picker
	return picker


## A line of explanation (dim): introducing the form before the first field,
## else under the field above.
func add_note(text: String) -> Label:
	var note: Label = Label.new()
	note.text = tr(text)
	note.theme_type_variation = &"DimLabel"
	# Wrapping needs a width up front, or the label measures itself tall.
	note.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	note.custom_minimum_size.x = float(mini(get_theme_constant(&"note_width", THEME_TYPE), _width))
	if _box.get_child_count() == 0:
		_intro.add_child(note)
		_intro.show()
	else:
		_add_label("")
		_box.add_child(note)
	return note


func field(key: String) -> Control:
	return _fields.get(key)


## Current values: text for lines, texts and choices, the chosen id for
## segments, bool for check boxes.
func values() -> Dictionary:
	var out: Dictionary = {}
	for key: String in _fields:
		var control: Control = _fields[key]
		if control is LineEdit:
			var text: String = (control as LineEdit).text
			out[key] = text if key in _secrets else text.strip_edges()
		elif control is TextEdit:
			out[key] = (control as TextEdit).text
		elif control is CheckBox:
			out[key] = (control as CheckBox).button_pressed
		elif control is OptionButton:
			var choice: OptionButton = control as OptionButton
			out[key] = choice.get_item_text(choice.selected) if choice.selected >= 0 else ""
		elif control is SegmentedControl:
			out[key] = (control as SegmentedControl).value()
		elif control is ColorPickerButton:
			out[key] = "#" + (control as ColorPickerButton).color.to_html(false)
	return out


func error_text() -> String:
	return _error


func open() -> void:
	_opened_from = OwnedWindow.focused(get_tree())
	# A question with only a line has no fields: no gap for them.
	_box.visible = _box.get_child_count() > 0
	_validate()
	_fit_label_column()
	_fit_lists()
	# Shrink to this form's fields (an earlier, larger form set the size).
	reset_size()
	popup_centered(Vector2i(_width, 0))
	# Wrapped notes measure themselves tall until laid out at full width.
	_shrink_to_content.call_deferred()
	for key: String in _fields:
		var control: Control = _fields[key]
		if control is LineEdit or control is TextEdit:
			control.grab_focus()
			if control is LineEdit:
				(control as LineEdit).select_all()
			return
	get_ok_button().grab_focus()


# The main window gets the focus of a form that closes; a window kept above it
# that opened the form takes it back at once: later, it would take it from
# (and close) a popover opened right after the form.
func _return_focus() -> void:
	if visible:
		return
	if is_instance_valid(_opened_from) and _opened_from.visible:
		_opened_from.grab_focus()
	_opened_from = null


## Submits like the OK button, if the form is valid. Returns whether it did.
func submit() -> bool:
	if not _validate():
		return false
	if hide_on_submit:
		hide()
	_submit()
	return true


func _submit() -> void:
	if _on_submit.is_valid():
		_on_submit.call(values())


func _validate() -> bool:
	_error = tr(String(validator.call(values()))) if validator.is_valid() else ""
	get_ok_button().disabled = not _error.is_empty()
	get_ok_button().tooltip_text = _error
	_menu_button.disabled = not _error.is_empty()
	return _error.is_empty()


func _touch(key: String) -> void:
	field_changed.emit(key)
	_validate()


func _on_line_changed(text: String, line: LineEdit) -> void:
	# A line of an earlier form can still report as it leaves the tree.
	var found: Variant = _fields.find_key(line)
	if found == null:
		return
	var key: String = String(found)
	if key in _ref_names and text.contains(" "):
		var caret: int = line.caret_column
		line.text = text.replace(" ", "-")
		line.caret_column = caret
	_touch(key)


## The label column's cell for the next field: `text`, or empty space.
## `top` keeps it at the top of a tall field.
## A form without labelled fields (only check boxes and notes) drops the
## label column, so its fields line up with the intro.
func _fit_label_column() -> void:
	var labelled: bool = false
	for i: int in range(0, _box.get_child_count(), 2):
		labelled = labelled or not (_box.get_child(i) as Label).text.is_empty()
	_box.columns = 2 if labelled else 1
	if not labelled:
		for i: int in range(0, _box.get_child_count(), 2):
			(_box.get_child(i) as Control).hide()


func _shrink_to_content() -> void:
	if visible:
		# The dialog wraps its contents: a zero height becomes the least that fits.
		size = Vector2i(maxi(size.x, _width), 0)


func _add_label(text: String, top: bool = false) -> void:
	# Fields added after `open` show the grid `open` hid while it was empty.
	_box.show()
	var label: Label = Label.new()
	label.text = text
	label.custom_minimum_size.x = float(get_theme_constant(&"label_width", THEME_TYPE))
	label.size_flags_vertical = Control.SIZE_SHRINK_BEGIN if top else Control.SIZE_SHRINK_CENTER
	_box.add_child(label)


func _apply_theme() -> void:
	var separation: int = get_theme_constant(&"separation", THEME_TYPE)
	_box.add_theme_constant_override(&"v_separation", separation)
	_box.add_theme_constant_override(&"h_separation", separation * 2)
	_intro.add_theme_constant_override(&"separation", separation)
	($Box as VBoxContainer).add_theme_constant_override(&"separation",
			get_theme_constant(&"section_separation", THEME_TYPE))
