class_name DiffFind
extends PanelContainer
## Find in file: a bar floating at a `DiffView`'s top-right corner that
## finds text in the whole file the view shows (a diff, its folded gaps
## included, or a blame), through the session's `set_find`/`find_*` calls
## for the view's slot. A `FilterField` holds the text, the count ("2/7"),
## previous and next and the options (Match case, Whole word, Regex); a
## close button ends it. No match shows "0/0" in the error colour; a regex
## that does not compile shows its error on a line under the field. Every match is tinted in the text (the view draws its
## rows' `found` pairs) and marked on the minimap's strip; the current one is
## stronger.
##
## Typing lands on the first match from where the bar opened. Enter,
## Shift+Enter, the arrows and F3 / Shift+F3 (`diff.find_next`) step through
## the matches, wrapping; stepping onto a match in a folded gap opens the gap
## around it (one that typing landed on opens on the next step). The bar
## stays open when the view shows another file, which is searched from its
## top. Escape (or ✕) closes it and leaves the caret at the current match.
##
## Where the view's file can be typed in (Changes' One file and the Files
## view, `replace_toast` set), Ctrl+H (`open_replace`) shows a replace row
## under the field: Replace (Enter in it) replaces the current match through the draft and goes on to
## the next, stepping over matches on removed lines; Replace all
## (Ctrl+Alt+Enter) replaces every match in the file's lines as one undo
## step and says how many in a toast, with those left on removed lines. In
## the conflict resolver the file's lines are those between the blocks and
## the chosen ones: matches in an open block's sides are stepped over and
## left, and the toast counts them.

## The matches or the current one changed, or the bar closed.
signal matches_changed

const THEME_TYPE: StringName = &"DiffFindBar"
## A longer selection is not what to find: the bar opens with the last text.
const LONGEST_TEXT: int = 1000
const GROUP: StringName = &"diff_finds"
const FILTER_FIELD: PackedScene = preload("res://ui/filter_field/filter_field.tscn")
const OPTION_CHIPS: Array[Dictionary] = [
	{"id": "match_case", "icon": "TextFile", "label": "Match case"},
	{"id": "whole_word", "icon": "SelectAll", "label": "Whole word"},
	{"id": "regex", "icon": "Regex", "label": "Regex", "tooltip": "Regular expression"},
]

## What the last find looked for, in any view: a bar opens with it.
static var last_text: String = ""
static var last_options: PackedStringArray = PackedStringArray()

## `() -> RepoSession`: the session whose `slot` the view shows.
var session_source: Callable = Callable()
## The view's slot for `RepoSession.set_find` (`changes`, `commit`,
## `compare`, `file`, `blame` or `search`).
var slot: String = ""
## Another file shows where the view scrolled it (Search's preview, on the
## selected result): its matches are counted, and none is current until a
## step from there (`look_from`).
var keeps_place: bool = false
## `() -> bool`: whether the view shows something to find in now (Changes'
## changed side of a conflict without blocks does not); always when unset.
var available: Callable = Callable()

## `func(text: String, note: String) -> void`: shows Replace all's result
## (`note`, muted, names the matches only on removed lines, or left in the
## resolver's open blocks). Set where the
## view's file can be typed in (Changes): only then can the bar replace.
var replace_toast: Callable = Callable()

var _view: DiffView = null
var _field: FilterField = FILTER_FIELD.instantiate() as FilterField
var _row: HBoxContainer = HBoxContainer.new()
var _replace_row: HBoxContainer = HBoxContainer.new()
var _replace_field: FilterField = FILTER_FIELD.instantiate() as FilterField
var _replace_buttons: Array[Button] = []
## Under the close button, so the two fields line up.
var _replace_spacer: Control = Control.new()
## After a Replace: the draft position the next match is looked for from,
## once the rows show the edit; x -1 for none.
var _after_replace: Vector2i = Vector2i(-1, -1)
var _close: Button = Button.new()
var _match_buttons: Array[Button] = []
## The current match and the number of matches (-1: nothing to search).
var _index: int = -1
var _count: int = -1
var _partial: bool = false
var _capped: bool = false
## The current match as the view shows it: `(row, side, start, end)`; row -1
## while it sits in a folded gap (or there is none).
var _current: Vector4i = Vector4i(-1, 0, 0, 0)
## The current match is in a folded gap, not opened yet.
var _hidden_current: bool = false
## A match whose gap is opening, to go to once the rows show it; -1 none.
var _revealing: int = -1
## Where a new text is looked for from: `(row, side, column)`; column -1
## for the row's start (a folded gap it opens included).
var _origin: Vector3i = Vector3i(0, 0, -1)
## The rows are read again from here (they changed for the find).
var _own_reload: bool = false
## Where the caret was when the bar last opened or closed: Find's own doing,
## so its word is not what to find.
var _left_at: Vector3i = Vector3i(-1, 0, 0)
## Why the regex does not compile ("" when it does, or without Regex).
var _pattern_error: String = ""
## The regex's error, under the field while the pattern does not compile.
var _error_label: Label = Label.new()


func _init() -> void:
	visible = false
	add_to_group(GROUP)
	theme_type_variation = THEME_TYPE
	mouse_filter = Control.MOUSE_FILTER_STOP


func setup(view: DiffView) -> void:
	_view = view
	_view.resized.connect(_layout)


func _ready() -> void:
	var column: VBoxContainer = VBoxContainer.new()
	column.add_theme_constant_override(&"separation", 2)
	add_child(column)
	_row.add_theme_constant_override(&"separation", 2)
	column.add_child(_row)
	_error_label.theme_type_variation = &"FindError"
	_error_label.auto_translate_mode = Node.AUTO_TRANSLATE_MODE_DISABLED
	_error_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_error_label.clip_text = true
	_error_label.mouse_filter = Control.MOUSE_FILTER_STOP
	_error_label.visible = false
	column.add_child(_error_label)
	_replace_row.add_theme_constant_override(&"separation", 2)
	_replace_row.visible = false
	column.add_child(_replace_row)
	_field.escape_cancels = true
	_field.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_row.add_child(_field)
	_field.placeholder = "Find"
	for entry: Array in [[&"ChevronUp", false], [&"ChevronDown", true]]:
		var button: Button = _field.add_button(entry[0], _step_tip(entry[1]))
		button.theme_type_variation = &"FilterFieldStep"
		button.pressed.connect(step.bind(entry[1]))
		_match_buttons.append(button)
	var options: OptionsPopover = _field.add_options()
	options.add_section("Find", &"", &"Search")
	var chips: Array[Dictionary] = []
	chips.assign(OPTION_CHIPS)
	options.add_chips("", chips)
	_close.icon = AppTheme.icon(&"Close")
	_close.flat = true
	_close.focus_mode = Control.FOCUS_NONE
	_close.theme_type_variation = &"SmallIconButton"
	_close.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_close.pressed.connect(close)
	_row.add_child(_close)
	_field.changed.connect(_on_changed)
	_field.submitted.connect(func(backwards: bool) -> void: step(not backwards))
	_field.cancelled.connect(close)
	_field.done.connect(_on_done)
	_replace_field.show_icon = false
	_replace_field.escape_cancels = true
	_replace_field.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_replace_row.add_child(_replace_field)
	_replace_field.placeholder = "Replace"
	for entry: Array in [[&"Replace", false], [&"ReplaceAll", true]]:
		var all: bool = entry[1]
		var button: Button = _replace_field.add_button(entry[0], "")
		button.pressed.connect(replace_all if all else replace_one)
		_replace_buttons.append(button)
	_replace_row.add_child(_replace_spacer)
	_replace_field.submitted.connect(func(_backwards: bool) -> void: replace_one())
	_replace_field.cancelled.connect(close)
	_replace_field.done.connect(_on_done)
	_update_tooltips()


## The field is done (Enter's focus move): back to the view.
func _on_done() -> void:
	_view.grab_focus()


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_update_tooltips()
		_show_count()
	elif what == NOTIFICATION_THEME_CHANGED:
		_layout()


func _update_tooltips() -> void:
	_close.tooltip_text = TooltipCard.text_for(tr("Close"), "Escape")
	for i: int in _match_buttons.size():
		_match_buttons[i].tooltip_text = _step_tip(i == 1)
	_replace_buttons[0].tooltip_text = TooltipCard.text_for(tr("Replace"), "Enter")
	# The key is the action's (registered after the bar is made: read on open).
	_replace_buttons[1].tooltip_text = TooltipCard.text_for(tr("Replace all"),
			Actions.shortcut_text(&"diff.replace_all"))


func _step_tip(next: bool) -> String:
	return TooltipCard.text_for(tr("Next match"), "Enter") if next \
			else TooltipCard.text_for(tr("Previous match"), "Shift+Enter")


func session() -> RepoSession:
	return session_source.call() as RepoSession if session_source.is_valid() else null


func field() -> FilterField:
	return _field


func close_button() -> Button:
	return _close


func replace_field() -> FilterField:
	return _replace_field


## Replace and Replace all, for tests.
func replace_buttons() -> Array[Button]:
	return _replace_buttons


## Whether the replace row shows.
func is_replacing() -> bool:
	return visible and _replace_row.visible


## Whether the view's file takes replacing: it can be typed in (Changes' One
## file, the Files view).
func can_replace() -> bool:
	return replace_toast.is_valid() and _view != null and _view.editor != null \
			and _view.editor.slot in ["changes", "files"] and can_open() \
			and (_view.editor.editable() or _view.editor.can_take())


## Opens the bar with the replace row (Ctrl+H), the replace field focused.
func open_replace() -> void:
	if not can_replace():
		return
	open()
	if not visible:
		return
	# Its text is read by the time Replace is pressed.
	_claim_text()
	_replace_row.show()
	_update_tooltips()
	_layout()
	_update_replace_buttons()
	_replace_field.focus_text()


## Makes the view the one its file is typed in from; the bar over the cards
## of All files has no view of its own.
func _claim_text() -> void:
	if _view != null and _view.editor != null:
		_view.editor.claim(func() -> void: pass)


## Replaces the current match and goes on to the next; a match not on the
## file's lines (a removed line), or none shown yet, is stepped over first.
func replace_one() -> void:
	if not is_replacing() or not can_replace() or _count <= 0:
		return
	_claim_text()
	var line: int = _file_line()
	if line < 0:
		_step_to_file_line()
		return
	var result: Dictionary = session().draft_replace_found(_replace_field.text(), false, line,
			_current.z, _current.w, Vector2i(line, _current.z))
	if int(result.get("replaced", 0)) <= 0:
		step(true)
		return
	_after_replace = result["caret"]


## Replaces every match in the file's lines (one undo step) and says how
## many in a toast, with those left on removed lines (in the resolver, in
## its open blocks).
func replace_all() -> void:
	if not is_replacing() or not can_replace() or _count <= 0:
		return
	_claim_text()
	var line: int = _file_line()
	var caret: Vector2i = Vector2i(line, _current.z) if line >= 0 else Vector2i(0, 0)
	var result: Dictionary = session().draft_replace_found(_replace_field.text(), true, 0, 0, 0, caret)
	var replaced: int = int(result.get("replaced", 0))
	var skipped: int = int(result.get("skipped", 0))
	if replaced <= 0 and skipped <= 0:
		return
	var caret_after: Vector2i = result["caret"]
	if caret_after.x >= 0:
		_after_replace = caret_after
	var title: String = tr("1 match replaced") if replaced == 1 else tr("%d matches replaced") % replaced
	var note: String = ""
	if skipped > 0:
		var resolver: bool = String(session().diff_info().get("kind", "")) == "conflict"
		note = (tr("%d more in conflict blocks") if resolver else tr("%d more only in removed lines")) % skipped
	replace_toast.call(title, note)


## The draft line the current match is on, or -1: none shown, in a folded
## gap, or not on the file's lines (a removed line, the left side).
func _file_line() -> int:
	if _current.x < 0 or _hidden_current or _current.y != _view.edit_side():
		return -1
	return _view.editable_line(_current.x)


## Steps on to the next match on the file's lines (one in a folded gap
## stops there: its gap opens).
func _step_to_file_line() -> void:
	for i: int in _count:
		step(true)
		if _revealing >= 0 or _current.x < 0 or _file_line() >= 0:
			return


func _update_replace_buttons() -> void:
	for button: Button in _replace_buttons:
		button.disabled = _count <= 0 or not _pattern_error.is_empty() or not can_replace()


func is_open() -> bool:
	return visible


## Whether the view shows text to find in.
func can_open() -> bool:
	return _view != null and _view.is_visible_in_tree() and _view.row_count() > 0 and session() != null \
			and (not available.is_valid() or bool(available.call()))


## The text selected in `view` when it is one to find: on one line, and not
## too long; else "".
static func selection_to_find(view: DiffView) -> String:
	var from: Vector2i = view.selection_anchor()
	var to: Vector2i = view.selection_caret()
	return view.selected_text() if from.x == to.x and absi(from.y - to.y) <= LONGEST_TEXT else ""


## What to find in `view`: its one-line selection, else the word at its drawn
## caret (unless the caret is still at `left_at`, where the bar left it), else
## the last text.
static func text_to_find(view: DiffView, left_at: Vector3i) -> String:
	var text: String = selection_to_find(view)
	if text.is_empty() and caret_spot(view) != left_at:
		text = view.word_at_caret()
	return text if not text.is_empty() else last_text


## `view`'s caret as `(row, side, column)`.
static func caret_spot(view: DiffView) -> Vector3i:
	var caret: Vector2i = view.selection_caret()
	return Vector3i(caret.x, view.selection_side(), caret.y)


## Opens the bar (or focuses it again) with `text_to_find`, selected; finds
## it from the caret (else the top row).
func open() -> void:
	if not can_open():
		return
	var text: String = text_to_find(_view, _left_at)
	_left_at = caret_spot(_view)
	var caret: Vector2i = _view.selection_anchor() if _view.has_selection() else _view.selection_caret()
	if _view.has_selection():
		var ends: Array[Vector2i] = [_view.selection_anchor(), _view.selection_caret()]
		ends.sort()
		caret = ends[0]
	if caret.x >= 0:
		# On a header (a picked row, not text), from the row's start: the
		# lines of the gap it opens come first.
		var kind: int = int(_view.line(caret.x).get("kind", DiffView.KIND_HUNK))
		var on_text: bool = kind not in [DiffView.KIND_HUNK, DiffView.KIND_MARKER]
		_origin = Vector3i(caret.x, _view.selection_side(),
				_view.file_column(caret.x, caret.y) if on_text else -1)
	else:
		_origin = Vector3i(_view.first_visible_row(), 0, -1)
	var was_open: bool = visible
	show()
	_layout()
	if not was_open:
		# Every view's bar opens with the last find's options, on and off.
		for chip: Dictionary in OPTION_CHIPS:
			var id: String = String(chip["id"])
			_field.options_popover().set_value(id, last_options.has(id))
		_field.refresh_options()
	if was_open and text == _field.text():
		_field.focus_text()
		return
	_field.set_text(text)
	_field.focus_text()


## Closes the bar: the matches go, the caret goes to the current match.
func close() -> void:
	if not visible:
		return
	hide()
	_replace_row.hide()
	_after_replace = Vector2i(-1, -1)
	var current: Vector4i = _current
	_index = -1
	_count = -1
	_current = Vector4i(-1, 0, 0, 0)
	_hidden_current = false
	_revealing = -1
	_pattern_error = ""
	_error_label.hide()
	var target: RepoSession = session()
	if target != null:
		target.set_find(slot, "", {})
	_view.find_current = _current
	_view.minimap().find_source = Callable()
	_reload_rows()
	_view.grab_focus()
	if current.x >= 0:
		var caret: Vector2i = Vector2i(current.x, _view.text_column(current.x, current.z))
		_view.set_text_selection(caret, caret, true, current.y)
		if _view.editor != null:
			_view.editor.pointer_selected()
	_left_at = caret_spot(_view)
	matches_changed.emit()


## Goes to the next match (`forward`) or the previous one, wrapping; one in
## a folded gap opens it.
func step(forward: bool) -> void:
	if not visible or _count <= 0:
		return
	var index: int = _index
	if _revealing >= 0:
		# A gap is still opening for the last step: step on from its match.
		index = posmod(_revealing + (1 if forward else -1), _count)
		_revealing = -1
	elif index < 0 or index >= _count:
		index = _nearest(forward)
	elif not _hidden_current:
		index = posmod(index + (1 if forward else -1), _count)
	_go_to(index, true)


## What the count says ("2/7", "No matches").
func count_text() -> String:
	return _field.count_text()


## The current match's index (-1 for none) and the number of matches.
func current_index() -> int:
	return _index


func match_count() -> int:
	return _count


## The view's rows were read again (`keep`: the same file; else another
## file or commit, searched from its top).
func rows_changed(keep: bool) -> void:
	if not keep:
		_left_at = Vector3i(-1, 0, 0)
	if not visible or _own_reload:
		return
	if available.is_valid() and not bool(available.call()):
		close()
		return
	if _replace_row.visible and not can_replace():
		_replace_row.hide()
		_layout()
	if not keep:
		# Another file: the query is set again (the session may be another).
		_origin = Vector3i(0, 0, -1)
		_apply(false)
		if keeps_place:
			look_from(0)
		else:
			_land()
		return
	_recount()
	if _after_replace.x >= 0:
		# A replacement landed: on to the next match after it.
		var row: int = _view.editor.row_of(_after_replace.x) if _view.editor != null else -1
		var at: Vector3i = Vector3i(row, _view.edit_side(), _after_replace.y) if row >= 0 \
				else Vector3i(maxi(0, _current.x), _current.y, _current.w)
		_after_replace = Vector2i(-1, -1)
		_index = _nearest_to(at, true) if _count > 0 else -1
		_place(true)
		return
	if _revealing >= 0:
		var index: int = _revealing
		_revealing = -1
		_go_to(index, false)
	elif _current.x >= 0:
		# The same file read again (an edit, a reload): stay on the match at
		# the same place, or the next one.
		_index = _nearest_to(Vector3i(_current.x, _current.y, _current.z), true)
		_place(false)
	elif _index >= 0:
		# In a folded gap: its row may have moved.
		_place(false)
	elif _count > 0:
		# The matches came (the old file was read, the rows loaded).
		_land()
	else:
		_show_count()


func _on_changed() -> void:
	last_text = _field.text()
	last_options = _field.options()
	_apply(true)
	_land()


## Sets the text in the session and counts its matches.
func _apply(reload: bool) -> void:
	var target: RepoSession = session()
	if target == null:
		return
	var options: Dictionary = {}
	for id: String in _field.options():
		options[id] = true
	_pattern_error = target.set_find(slot, _field.text(), options)
	_view.minimap().find_source = func(split: bool, buckets: int) -> PackedByteArray:
		var source: RepoSession = session()
		return source.find_overview(slot, split, buckets) if source != null else PackedByteArray()
	if reload:
		_reload_rows()
	_recount()


## Lands on the first match from the origin, without opening a gap.
func _land() -> void:
	_index = -1
	_hidden_current = false
	_current = Vector4i(-1, 0, 0, 0)
	if _count > 0:
		_index = _nearest_to(_origin, true)
		_place(true)
	else:
		_view.find_current = _current
		_show_count()


## Makes no match current: the next step goes to the first one from row
## `row` on (or the last before it).
func look_from(row: int) -> void:
	_origin = Vector3i(row, 0, -1)
	_index = -1
	_revealing = -1
	_after_replace = Vector2i(-1, -1)
	_place(false)


func _recount() -> void:
	var target: RepoSession = session()
	var info: Dictionary = target.find_info(slot, _view.side_by_side) if target != null else {}
	_count = int(info.get("count", -1))
	_partial = bool(info.get("partial", false))
	_capped = bool(info.get("capped", false))
	if _index >= _count:
		_index = -1
	_view.minimap().refresh_find()


func _nearest(forward: bool) -> int:
	if _current.x >= 0:
		return _nearest_to(Vector3i(_current.x, _current.y, _current.z), forward)
	return _nearest_to(_origin, forward)


func _nearest_to(at: Vector3i, forward: bool) -> int:
	var target: RepoSession = session()
	if target == null:
		return -1
	return target.find_nearest(slot, _view.side_by_side, maxi(0, at.x), at.y, at.z, forward)


## Makes match `index` the current one and shows it; with `reveal`, one in a
## folded gap opens it (the rows reload, then it shows).
func _go_to(index: int, reveal: bool) -> void:
	_index = index
	var target: RepoSession = session()
	if target == null or index < 0:
		return
	var found: Dictionary = target.find_match(slot, _view.side_by_side, index)
	if found.is_empty():
		return
	if int(found["gap"]) >= 0 and reveal:
		_revealing = index
		target.find_reveal(slot, int(found["gap"]), int(found["offset"]))
		return
	_place(true)


## Shows the current match: tinted and scrolled to (`scroll`), or, while it
## sits in a folded gap, the row that opens the gap.
func _place(scroll: bool) -> void:
	var target: RepoSession = session()
	var found: Dictionary = {}
	if target != null and _index >= 0:
		found = target.find_match(slot, _view.side_by_side, _index)
	if found.is_empty():
		_current = Vector4i(-1, 0, 0, 0)
		_hidden_current = false
	else:
		var row: int = int(found["row"])
		_hidden_current = int(found["gap"]) >= 0
		_current = Vector4i(-1 if _hidden_current else row, int(found["side"]), int(found["start"]), int(found["end"]))
		if scroll:
			_view.reveal_text(row, _current.y, _current.z, _current.w)
	_view.find_current = _current
	var strip_at: float = -1.0
	if target != null and _index >= 0:
		strip_at = target.find_strip_position(slot, _view.side_by_side, _index)
	_view.minimap().find_position = strip_at
	_show_count()


func _show_count() -> void:
	matches_changed.emit()
	if not is_node_ready() or _show_pattern_error():
		return
	if _field.text().is_empty() or _count < 0:
		_field.set_count("")
	elif _count == 0 and not _partial:
		_show_no_matches()
	else:
		var more: String = "+" if _partial or _capped else ""
		var at: String = str(_index + 1) if _index >= 0 else "–"
		_field.set_count("%s/%d%s" % [at, _count, more])
	for button: Button in _match_buttons:
		button.disabled = _count <= 0
	_update_replace_buttons()


## "0/0" in the error colour, "No matches" in its tooltip.
func _show_no_matches() -> void:
	_field.set_count("0/0", true)
	_field.count_label().tooltip_text = tr("No matches")


## Shows the regex's error under the field while it does not compile (no
## count); false when it compiles (the line hidden).
func _show_pattern_error() -> bool:
	var shown: bool = _error_label.visible
	_error_label.visible = not _pattern_error.is_empty()
	if shown != _error_label.visible:
		_layout()
	if _pattern_error.is_empty():
		return false
	_error_label.text = _pattern_error.left(1).to_upper() + _pattern_error.substr(1)
	_error_label.tooltip_text = _error_label.text
	_field.set_count("")
	for button: Button in _match_buttons:
		button.disabled = true
	_update_replace_buttons()
	return true


## Why the regex does not compile ("" when it does), for tests.
func pattern_error() -> String:
	return _pattern_error


## The line under the field that shows `pattern_error`, for tests.
func pattern_error_label() -> Label:
	return _error_label


func _reload_rows() -> void:
	_own_reload = true
	_view.invalidate()
	_own_reload = false


## Places the bar again (what is beside the text got wider or narrower).
func relayout() -> void:
	_layout()


## At the view's top-right corner, left of its minimap or scroll bar.
func _layout() -> void:
	if _view == null:
		return
	var margin: float = float(get_theme_constant(&"margin", THEME_TYPE))
	var width: float = float(get_theme_constant(&"width", THEME_TYPE))
	var room: float = _view.size.x - _view.edge_width() - margin * 2.0
	width = clampf(width, minf(room, 120.0), maxf(room, 120.0))
	_replace_spacer.custom_minimum_size.x = _close.get_combined_minimum_size().x
	size = Vector2(width, get_combined_minimum_size().y)
	position = Vector2(maxf(margin, _view.size.x - _view.edge_width() - margin - width), margin)
