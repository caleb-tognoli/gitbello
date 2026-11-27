class_name AbsorbDialog
extends ConfirmationDialog
## Absorb's preview (UX.md History editing): where each change goes before
## anything is rewritten. On top, the force-push warning while a pushed
## commit is ticked; then a section per commit that takes changes ("“Fix
## login” · 2", History's outgoing icon when it is not pushed yet), each with
## a check box and its files with theirs, so a commit or one of its files
## can be left out (pushed commits start unticked); then Stays (what does
## not move, with why; for a commit absorbed, what it keeps or that it is
## removed). Each file row's hover card shows its lines. The primary button
## says how many changes move. The source is the ticked changes, or a commit
## of the current branch. It opens once the check arrives, or after
## `OPEN_DELAY` with a spinner, so a fast check opens on the filled preview.

## Run Absorb on `source` (a commit, or "" for the ticked changes), leaving
## out `skipped` (`"<commit oid>:<path>"` per file left out).
signal absorb_requested(source: String, skipped: PackedStringArray)

## How long the dialog waits for the check before it opens with a spinner.
const OPEN_DELAY: float = 0.2
## Card lines are cut past this many characters.
const CARD_WIDTH: int = 80

## Why a change stays, by `RepoSession.absorb_check`'s reason.
const STAY_REASONS: Dictionary[String, String] = {
	"no_owner": "No commit owns these lines",
	"added": "New file",
	"deleted": "Deleted file",
	"binary": "Binary file",
	"mode": "File mode change",
}

## A file row whose hover card shows its lines (`make` builds it).
class CardRow extends HBoxContainer:
	var make: Callable

	func _make_custom_tooltip(_for_text: String) -> Object:
		return make.call() if make.is_valid() else null


var session: RepoSession = null:
	set(value):
		if session != null:
			session.absorb_check_ready.disconnect(_on_check)
		session = value
		if session != null:
			session.absorb_check_ready.connect(_on_check)

## The commit absorbed (its subject in `_subject`), or "" for the ticked changes.
var _source: String = ""
var _subject: String = ""
## The check once it arrived (`RepoSession.absorb_check`), and why it failed.
var _check: Dictionary = {}
var _failure: String = ""
## Waiting for the check (or `OPEN_DELAY`) to open.
var _opening: bool = false
## Files left out, as `"<commit oid>:<path>"`.
var _skipped: Dictionary[String, bool] = {}
## The shown commits' check boxes and their files' (by commit oid).
var _commit_boxes: Dictionary[String, CheckBox] = {}
var _file_boxes: Dictionary[String, Array] = {}
## The file rows by `"<commit oid>:<path>"` (Stays' by `":<path>"`).
var _rows: Dictionary[String, CardRow] = {}

var _box: VBoxContainer = VBoxContainer.new()
var _checking: HBoxContainer = HBoxContainer.new()
var _final: Label = Label.new()
var _warning_row: HBoxContainer = HBoxContainer.new()
var _warning_icon: TextureRect = TextureRect.new()
var _warning: Label = Label.new()
var _sections: VBoxContainer = VBoxContainer.new()
var _stays: MergeSection = MergeSection.new()
## "2 files" at the end of Stays' header.
var _stays_count: Label = null


func _ready() -> void:
	get_ok_button().theme_type_variation = &"PrimaryButton"
	get_ok_button().icon = AppTheme.icon(&"GitAbsorb")
	FormDialog.align_right(self, get_ok_button())
	confirmed.connect(func() -> void: absorb_requested.emit(_source, skipped()))
	add_child(_box)
	_checking.add_child(LoadingSpinner.new())
	var checking: Label = Label.new()
	checking.text = tr("Matching changes…")
	checking.theme_type_variation = &"DimLabel"
	_checking.add_child(checking)
	_box.add_child(_checking)
	_final.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_final.custom_minimum_size.x = 1.0
	_box.add_child(_final)
	_warning_icon.texture = AppTheme.tintable_icon(&"StatusWarning")
	_warning_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_warning_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_warning_icon.custom_minimum_size = Vector2(16, 16)
	_warning_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_warning_row.add_child(_warning_icon)
	_warning.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_warning.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_warning.custom_minimum_size.x = 1.0
	_warning_row.add_child(_warning)
	_box.add_child(_warning_row)
	_sections.add_theme_constant_override(&"separation", 4)
	_box.add_child(_sections)
	_stays.folded_changed.connect(_fit_later)
	_stays.chevron_after_title = true
	_stays_count = _header_count(_stays)
	_box.add_child(_stays)
	_apply_theme()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_apply_theme()
		if visible:
			_render()
	elif what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		(_checking.get_child(1) as Label).text = tr("Matching changes…")
		if visible:
			_render()


## Opens the preview of commit `oid` (subject `commit_subject`), or of the
## ticked changes when `oid` is empty: once the check arrives, or after
## `OPEN_DELAY` with a spinner.
func open(oid: String = "", commit_subject: String = "") -> void:
	_source = oid
	_subject = commit_subject
	_check = {}
	_failure = ""
	_skipped.clear()
	var job: int = session.load_absorb_check(oid) if session != null else -1
	if job < 0:
		_failure = tr("Nothing to absorb")
		_show()
		return
	_opening = true
	get_tree().create_timer(OPEN_DELAY).timeout.connect(func() -> void:
		if _opening:
			_show())


## Whether it waits for the check to open (for tests).
func is_opening() -> bool:
	return _opening


## The subject of the commit absorbed ("" for the ticked changes).
func subject() -> String:
	return _subject


## The files left out, as `"<commit oid>:<path>"`.
func skipped() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for key: String in _skipped:
		out.append(key)
	return out


## The commits that take changes, as shown (for tests): "“subject” · n".
func target_texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for section: Node in _sections.get_children():
		var section_of: MergeSection = section as MergeSection
		out.append("%s · %s" % [section_of.header_text(), (section_of.get_meta(&"count") as Label).text])
	return out


## What stays, as shown (for tests): "path · why".
func stay_texts() -> PackedStringArray:
	return _stays.row_keys() if _stays.visible else PackedStringArray()


## Stays' header ("Stays · 2", "“Polish” keeps 1 change"), or "" when hidden.
func stays_title() -> String:
	return _stays.header_text() if _stays.visible else ""


## The count at the end of Stays' header, as shown (for tests): "2 files".
func stays_count() -> String:
	return _stays_count.text if _stays.visible else ""


## The check box of commit `oid`'s section, or null.
func commit_box(oid: String) -> CheckBox:
	return _commit_boxes.get(oid, null)


## The check box of `path` in commit `oid`'s section, or null.
func file_box(oid: String, path: String) -> CheckBox:
	for box: CheckBox in _file_boxes.get(oid, []):
		if String(box.get_meta(&"path")) == path:
			return box
	return null


## The row of `path` in commit `oid`'s section (Stays' for an empty `oid`), or null.
func file_row(oid: String, path: String) -> Control:
	return _rows.get(_key(oid, path), null)


## The hover card of `path` in commit `oid`'s section (Stays' for an empty
## `oid`), or null.
func card(oid: String, path: String) -> TooltipCard:
	var row: CardRow = _rows.get(_key(oid, path), null)
	return row.make.call() if row != null else null


## The force-push warning, or "" when hidden.
func warning_text() -> String:
	return _warning.text if _warning_row.visible else ""


func is_checking() -> bool:
	return _check.is_empty() and _failure.is_empty()


func _show() -> void:
	_opening = false
	_render()
	popup_centered(Vector2i(get_theme_constant(&"width", MergeDialog.THEME_TYPE), 0))
	_fit_later()


func _on_check() -> void:
	if not visible and not _opening:
		return
	_check = session.absorb_check()
	if _check.is_empty():
		_failure = session.absorb_check_error()
		if _failure.is_empty():
			_failure = tr("Nothing to absorb")
	else:
		# Pushed commits start unticked: rewriting them needs a force push.
		for target: Dictionary in _check["targets"]:
			if bool(target["pushed"]):
				for file: Dictionary in target["files"]:
					_set_skipped(String(target["oid"]), String(file["path"]), true)
	if _opening:
		_show()
	else:
		_render()


## Builds the sections for the check, then the counts.
func _render() -> void:
	title = tr("Absorb %s") % ShortHash.subject(_subject, _source) if not _source.is_empty() \
			else tr("Absorb changes")
	var waiting: bool = is_checking()
	_checking.visible = waiting
	for child: Node in _sections.get_children():
		_sections.remove_child(child)
		child.queue_free()
	_commit_boxes.clear()
	_file_boxes.clear()
	_rows.clear()
	_stays.visible = false
	if waiting or not _failure.is_empty():
		_final.visible = not _failure.is_empty()
		_final.text = _failure
		_warning_row.visible = false
		get_ok_button().text = tr("Absorb")
		get_ok_button().disabled = true
		_fit_later()
		return
	for target: Dictionary in _check["targets"]:
		_sections.add_child(_target_section(target))
	var stays: Array = _check["stays_all"]
	_stays.clear_rows()
	for stay: Dictionary in stays:
		_stays.add_row(_stay_row(stay), "%s · %s" % [String(stay["path"]), String(stay["reason"])])
	# Folded while commits take changes: they are what the preview is for.
	if not _stays.touched:
		_stays.set_folded(_sections.get_child_count() > 0 and stays.size() > 3)
	_update()


## The counts, the commits' check boxes, the warning, Stays' header and the
## button, after a check box changed.
func _update() -> void:
	var changes: int = 0
	var left: int = 0
	var pushed_count: int = 0
	for target: Dictionary in _check["targets"]:
		var oid: String = String(target["oid"])
		var taken: int = 0
		for file: Dictionary in target["files"]:
			if not _skipped.has(_key(oid, String(file["path"]))):
				taken += int(file["changes"])
			else:
				left += int(file["changes"])
		changes += taken
		var box: CheckBox = _commit_boxes.get(oid, null)
		if box != null:
			box.set_pressed_no_signal(taken > 0)
		if taken > 0:
			pushed_count = maxi(pushed_count, int(target["rewrites_pushed"]))
	_warning_row.visible = pushed_count > 0
	if pushed_count > 0:
		_warning.text = (tr("1 pushed commit · needs a force push") if pushed_count == 1
				else tr("%d pushed commits · needs a force push") % pushed_count)
	_update_stays(left)
	var ok: Button = get_ok_button()
	_final.visible = changes == 0
	_final.text = tr("No commit owns these lines") if (_check["targets"] as Array).is_empty() \
			else tr("Nothing selected")
	ok.text = tr("Absorb") if changes == 0 else (tr("Absorb 1 change") if changes == 1 \
			else tr("Absorb %d changes") % changes)
	ok.disabled = changes == 0
	_fit_later()


## Stays' header: what stays (`left` changes left out included); for a
## commit absorbed, what it keeps or that it is removed (`_render` filled
## the rows).
func _update_stays(left: int) -> void:
	var stays: Array = _check["stays_all"]
	if _source.is_empty():
		_stays.visible = not stays.is_empty()
		_stays.set_title(tr("Stays"), -1)
		_set_stays_count(stays.size())
		return
	var kept: int = left
	for stay: Dictionary in stays:
		kept += maxi(int(stay["changes"]), 1)
	var commit_name: String = ShortHash.subject(_subject, _source)
	_stays.visible = true
	_set_stays_count(stays.size())
	if kept == 0:
		_stays.set_title(tr("%s is removed") % commit_name, -1)
	elif kept == 1:
		_stays.set_title(tr("%s keeps 1 change") % commit_name, -1)
	else:
		_stays.set_title(tr("%s keeps %d changes") % [commit_name, kept], -1)


## The check box, whether it is pushed, the subject and "2 changes" at the
## end; then a row per file, indented under the check box as a tree.
func _target_section(target: Dictionary) -> MergeSection:
	var oid: String = String(target["oid"])
	var section: MergeSection = MergeSection.new()
	section.max_height = _stays.max_height
	section.row_height = _stays.row_height
	section.set_title(ShortHash.subject(String(target["subject"]), oid).trim_prefix("“").trim_suffix("”"), -1)
	section.header().tooltip_text = "%s\n%s" % [String(target["subject"]), ShortHash.of(oid)]
	section.folded_changed.connect(_fit_later)
	section.chevron_after_title = true
	var box: CheckBox = CheckBox.new()
	box.tooltip_text = tr("Absorb into this commit")
	box.toggled.connect(func(on: bool) -> void:
		for file: Dictionary in target["files"]:
			_set_skipped(oid, String(file["path"]), not on)
		for box_of_file: CheckBox in _file_boxes.get(oid, []):
			box_of_file.set_pressed_no_signal(on)
		_update())
	var header_row: HBoxContainer = section.header_row()
	header_row.add_child(box)
	header_row.move_child(box, 0)
	var push: TextureRect = _push_state(bool(target["pushed"]))
	header_row.add_child(push)
	header_row.move_child(push, 1)
	_commit_boxes[oid] = box
	section.set_tree(box)
	var changes: int = int(target["changes"])
	_header_count(section).text = tr("1 change") if changes == 1 else tr("%d changes") % changes
	var boxes: Array = []
	for file: Dictionary in target["files"]:
		var path: String = String(file["path"])
		var row: CardRow = _file_row(file, "")
		var box_of_file: CheckBox = CheckBox.new()
		box_of_file.set_meta(&"path", path)
		box_of_file.tooltip_text = tr("Absorb this file's changes")
		box_of_file.set_pressed_no_signal(not _skipped.has(_key(oid, path)))
		box_of_file.toggled.connect(func(on: bool) -> void:
			_set_skipped(oid, path, not on)
			_update())
		row.add_child(box_of_file)
		row.move_child(box_of_file, 0)
		boxes.append(box_of_file)
		_rows[_key(oid, path)] = row
		section.add_row(row, path)
	_file_boxes[oid] = boxes
	return section


## The dim count at the end of `section`'s header ("2 changes"), its right
## edge on the counts of the rows below.
func _header_count(section: MergeSection) -> Label:
	var count: Label = Label.new()
	count.theme_type_variation = &"DimLabel"
	count.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	count.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	section.header_row().add_child(count)
	section.set_meta(&"count", count)
	# Inside the frame's right margin, as the rows' counts are.
	var end: Control = Control.new()
	end.custom_minimum_size.x = maxf(_box.get_theme_stylebox(&"panel", &"FormList").get_margin(SIDE_RIGHT)
			- float(_box.get_theme_constant(&"separation", &"HBoxContainer")), 0.0)
	section.header_row().add_child(end)
	return count


## "2 files" at the end of Stays' header; nothing when no file stays.
func _set_stays_count(files: int) -> void:
	_stays_count.text = "" if files == 0 else (tr("1 file") if files == 1 else tr("%d files") % files)


## History's outgoing icon for a commit not pushed yet; a remote's for a pushed one.
func _push_state(pushed: bool) -> TextureRect:
	var icon: TextureRect = TextureRect.new()
	icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	var side: float = float(get_theme_constant(&"outgoing_icon_size", CommitList.LIST_THEME_TYPE))
	icon.custom_minimum_size = Vector2(side, side)
	icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	icon.mouse_filter = Control.MOUSE_FILTER_STOP
	if pushed:
		icon.texture = AppTheme.tintable_icon(&"GitRemote")
		icon.modulate = get_theme_color(&"font_color", &"DimLabel")
		icon.tooltip_text = tr("Pushed")
	else:
		icon.texture = AppTheme.tintable_icon(&"GitPush")
		icon.modulate = get_theme_color(&"outgoing_color", CommitList.LIST_THEME_TYPE)
		icon.tooltip_text = CommitList.outgoing_text(session.history_info()) if session != null else ""
	return icon


## A file's row: its path and "N changes", with its hover card (`reason`
## under the path for what stays).
func _file_row(file: Dictionary, reason: String) -> CardRow:
	var path: String = String(file["path"])
	var changes: int = int(file["changes"])
	var row: CardRow = CardRow.new()
	# The card shows on the whole row (its labels pass the mouse up).
	row.tooltip_text = path
	row.mouse_filter = Control.MOUSE_FILTER_STOP
	row.make = func() -> TooltipCard: return _card(path, reason, file)
	var file_name: Label = Label.new()
	file_name.text = path
	file_name.mouse_filter = Control.MOUSE_FILTER_PASS
	file_name.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	file_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	row.add_child(file_name)
	var count: Label = Label.new()
	count.text = tr("1 change") if changes == 1 else tr("%d changes") % changes
	count.theme_type_variation = &"DimLabel"
	count.mouse_filter = Control.MOUSE_FILTER_PASS
	row.add_child(count)
	return row


func _stay_row(stay: Dictionary) -> CardRow:
	var changes: int = int(stay["changes"])
	var reason: String = tr(STAY_REASONS.get(String(stay["reason"]), "Stays"))
	var row: CardRow = _file_row(stay, reason)
	var why: Label = row.get_child(1) as Label
	why.text = reason if changes == 0 else "%s · %s" % [reason, why.text]
	_rows[_key("", String(stay["path"]))] = row
	return row


## The hover card of one file's changes: its path, why it stays, then its
## lines as the diff shows them (cut past `CARD_WIDTH`), and how many more.
func _card(path: String, reason: String, file: Dictionary) -> TooltipCard:
	var out: TooltipCard = TooltipCard.new().title(path)
	if not reason.is_empty():
		out.fact(reason)
	var lines: Array = file.get("lines", [])
	if not lines.is_empty():
		out.add_child(_card_code(lines))
	var more: int = int(file.get("more", 0))
	if more > 0:
		out.fact(tr("+1 more line") if more == 1 else tr("+%d more lines") % more)
	return out


func _card_code(lines: Array) -> RichTextLabel:
	var t: StringName = DiffView.DIFF_THEME_TYPE
	var code: RichTextLabel = RichTextLabel.new()
	code.mouse_filter = Control.MOUSE_FILTER_IGNORE
	code.fit_content = true
	code.scroll_active = false
	code.autowrap_mode = TextServer.AUTOWRAP_OFF
	code.add_theme_font_override(&"normal_font", get_theme_font(&"font", t))
	code.add_theme_font_size_override(&"normal_font_size", get_theme_font_size(&"font_size", t))
	var width: int = 0
	for line: Dictionary in lines:
		width = maxi(width, mini(String(line["text"]).length(), CARD_WIDTH) + 1)
	var palette: PackedColorArray = AppTheme.syntax_colors(_box, t, Color.TRANSPARENT)
	var first: bool = true
	for line: Dictionary in lines:
		if not first:
			code.newline()
		first = false
		var kind: String = String(line["kind"])
		var text: String = String(line["text"])
		if text.length() > CARD_WIDTH:
			text = text.left(CARD_WIDTH - 1) + "…"
		if kind == "hunk":
			code.push_color(get_theme_color(&"hunk_color", t))
			code.add_text(text)
			code.pop()
			continue
		var added: bool = kind == "added"
		# Padded to the widest line, so the tints make one block.
		code.push_bgcolor(get_theme_color(&"added_bg" if added else &"removed_bg", t))
		code.push_color(get_theme_color(&"added_mark" if added else &"removed_mark", t))
		code.add_text("+" if added else "-")
		code.pop()
		var colors: PackedColorArray = AppTheme.readable_colors(palette,
				get_theme_color(&"added_bg" if added else &"removed_bg", t))
		_add_tokens(code, text, line["syntax"], colors)
		code.add_text(" ".repeat(maxi(width - 1 - text.length(), 0)))
		code.pop()
	return code


## Adds `text` coloured by its `syntax` triples (start, end, kind id).
func _add_tokens(code: RichTextLabel, text: String, syntax: PackedInt32Array, palette: PackedColorArray) -> void:
	var at: int = 0
	var i: int = 0
	while i + 2 < syntax.size():
		var start: int = clampi(syntax[i], at, text.length())
		var end: int = clampi(syntax[i + 1], start, text.length())
		var kind: int = syntax[i + 2]
		i += 3
		if start > at:
			code.add_text(text.substr(at, start - at))
		if end > start:
			var color: Color = palette[kind] if kind >= 0 and kind < palette.size() else Color.TRANSPARENT
			if color.a > 0.0:
				code.push_color(color)
				code.add_text(text.substr(start, end - start))
				code.pop()
			else:
				code.add_text(text.substr(start, end - start))
		at = end
	if at < text.length():
		code.add_text(text.substr(at))


func _set_skipped(oid: String, path: String, skip: bool) -> void:
	if skip:
		_skipped[_key(oid, path)] = true
	else:
		_skipped.erase(_key(oid, path))


static func _key(oid: String, path: String) -> String:
	return "%s:%s" % [oid, path]


func _fit_later() -> void:
	_fit.call_deferred()


## Shrinks the dialog to its rows at its width, and centres it again; once
## more a frame later, when a label that just showed has wrapped at its
## real width (it is measured as tall as one letter wide first).
func _fit() -> void:
	if not visible:
		return
	var width: int = maxi(size.x, get_theme_constant(&"width", MergeDialog.THEME_TYPE))
	size = Vector2i(width, 0)
	await get_tree().process_frame
	if visible:
		size = Vector2i(width, 0)
		move_to_center()


func _apply_theme() -> void:
	_box.add_theme_constant_override(&"separation", get_theme_constant(&"separation", MergeDialog.THEME_TYPE))
	var rows: int = get_theme_constant(&"list_rows", MergeDialog.THEME_TYPE)
	var row_height: int = get_theme_constant(&"row_height", MergeDialog.THEME_TYPE)
	_stays.max_height = float(rows * row_height)
	_stays.row_height = float(row_height)
	_warning_icon.modulate = get_theme_color(&"warning_color", FormDialog.THEME_TYPE)
