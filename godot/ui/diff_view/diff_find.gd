class_name DiffFind
extends PanelContainer
## Find in file: a bar floating at a `DiffView`'s top-right corner that
## finds text in the whole file the view shows (a diff, its folded gaps
## included, or a blame), through the session's `set_find`/`find_*` calls
## for the view's slot. A `FilterField` holds the text, the count ("2/7"),
## previous and next and the options (Match case, Whole word); a close
## button ends it. Every match is tinted in the text (the view draws its
## rows' `found` pairs) and marked on the minimap's strip; the current one is
## stronger.
##
## Typing lands on the first match from where the bar opened. Enter,
## Shift+Enter, the arrows and F3 / Shift+F3 (`diff.find_next`) step through
## the matches, wrapping; stepping onto a match in a folded gap opens the gap
## around it (one that typing landed on opens on the next step). The bar
## stays open when the view shows another file, which is searched from its
## top. Escape (or ✕) closes it and leaves the caret at the current match.

const THEME_TYPE: StringName = &"DiffFindBar"
const GROUP: StringName = &"diff_finds"
const FILTER_FIELD: PackedScene = preload("res://ui/filter_field/filter_field.tscn")
const OPTION_CHIPS: Array[Dictionary] = [
	{"id": "match_case", "icon": "TextFile", "label": "Match case"},
	{"id": "whole_word", "icon": "SelectAll", "label": "Whole word"},
]

## What the last find looked for, in any view: a bar opens with it.
static var last_text: String = ""
static var last_options: PackedStringArray = PackedStringArray()

## `() -> RepoSession`: the session whose `slot` the view shows.
var session_source: Callable = Callable()
## The view's slot for `RepoSession.set_find` (`changes`, `commit`,
## `compare`, `file` or `blame`).
var slot: String = ""
## `() -> bool`: whether the view shows something to find in now (Changes'
## resolver does not); always when unset.
var available: Callable = Callable()

var _view: DiffView = null
var _field: FilterField = FILTER_FIELD.instantiate() as FilterField
var _row: HBoxContainer = HBoxContainer.new()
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


func _init() -> void:
	visible = false
	add_to_group(GROUP)
	theme_type_variation = THEME_TYPE
	mouse_filter = Control.MOUSE_FILTER_STOP


func setup(view: DiffView) -> void:
	_view = view
	_view.resized.connect(_layout)


func _ready() -> void:
	_row.add_theme_constant_override(&"separation", 2)
	add_child(_row)
	_field.escape_cancels = true
	_field.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_row.add_child(_field)
	_field.placeholder = "Find"
	for entry: Array in [[&"ChevronUp", false], [&"ChevronDown", true]]:
		var button: Button = _field.add_button(entry[0], _step_tip(entry[1]))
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
	_close.theme_type_variation = &"FilterFieldButton"
	_close.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_close.pressed.connect(close)
	_row.add_child(_close)
	_field.changed.connect(_on_changed)
	_field.submitted.connect(func(backwards: bool) -> void: step(not backwards))
	_field.cancelled.connect(close)
	_field.done.connect(_on_done)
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


func _step_tip(next: bool) -> String:
	return TooltipCard.text_for(tr("Next match"), "Enter") if next \
			else TooltipCard.text_for(tr("Previous match"), "Shift+Enter")


func session() -> RepoSession:
	return session_source.call() as RepoSession if session_source.is_valid() else null


func field() -> FilterField:
	return _field


func close_button() -> Button:
	return _close


func is_open() -> bool:
	return visible


## Whether the view shows text to find in.
func can_open() -> bool:
	return _view != null and _view.is_visible_in_tree() and _view.row_count() > 0 and session() != null \
			and (not available.is_valid() or bool(available.call()))


## Opens the bar (or focuses it again) with the one-line selection, else
## the last text, selected; finds it from the caret (else the top row).
func open() -> void:
	if not can_open():
		return
	var selected: String = _view.selected_text()
	var text: String = selected if not selected.is_empty() and not selected.contains("\n") else last_text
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
		_origin = Vector3i(caret.x, _view.selection_side(), caret.y if on_text else -1)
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
	var current: Vector4i = _current
	_index = -1
	_count = -1
	_current = Vector4i(-1, 0, 0, 0)
	_hidden_current = false
	_revealing = -1
	var target: RepoSession = session()
	if target != null:
		target.set_find(slot, "", {})
	_view.find_current = _current
	_view.minimap().find_source = Callable()
	_reload_rows()
	_view.grab_focus()
	if current.x >= 0:
		_view.set_text_selection(Vector2i(current.x, current.z), Vector2i(current.x, current.z), true, current.y)
		if _view.editor != null:
			_view.editor.pointer_selected()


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
	if not visible or _own_reload:
		return
	if available.is_valid() and not bool(available.call()):
		close()
		return
	if not keep:
		# Another file: the query is set again (the session may be another).
		_origin = Vector3i(0, 0, -1)
		_apply(false)
		_land()
		return
	_recount()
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
	target.set_find(slot, _field.text(), options)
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
	if not is_node_ready():
		return
	if _field.text().is_empty() or _count < 0:
		_field.set_count("")
	elif _count == 0 and not _partial:
		_field.set_count(tr("No matches"), true)
	else:
		var more: String = "+" if _partial or _capped else ""
		var at: String = str(_index + 1) if _index >= 0 else "–"
		_field.set_count("%s/%d%s" % [at, _count, more])
	for button: Button in _match_buttons:
		button.disabled = _count <= 0


func _reload_rows() -> void:
	_own_reload = true
	_view.invalidate()
	_own_reload = false


## At the view's top-right corner, left of its minimap.
func _layout() -> void:
	if _view == null:
		return
	var margin: float = float(get_theme_constant(&"margin", THEME_TYPE))
	var width: float = float(get_theme_constant(&"width", THEME_TYPE))
	var room: float = _view.size.x - _view.minimap().column_width() - margin * 2.0
	width = clampf(width, minf(room, 120.0), maxf(room, 120.0))
	size = Vector2(width, get_combined_minimum_size().y)
	position = Vector2(maxf(margin, _view.size.x - _view.minimap().column_width() - margin - width), margin)
