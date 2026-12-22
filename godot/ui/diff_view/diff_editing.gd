class_name DiffEditing
extends RefCounted
## Typing in a working copy's diff: the file's lines (unified, or the right
## side by side) take a text caret and the editor keys, through the
## session's draft (`RepoSession.draft_*`). In the resolver the lines outside
## conflict blocks do (those a block choice wrote included); a block's own
## lines stay read-only and the caret's moves step over them.
##
## The caret decides who gets a key. While a text caret is on a line of the
## file (put there by a click, a drag or the editor's own moves), keys edit
## it; on a removed line, a header, or lines picked from the keyboard, the
## diff keeps its own keys (Enter picks lines, Delete discards). Escape
## leaves the text for its line.
##
## The caret and the selection are draft positions (line, display column:
## tabs to the next multiple of 4), so keys pressed before the rows reload
## land where they should; the view shows them once its rows show their
## lines. Walking onto a line a gap hides opens the gap. Lines copied whole
## (Ctrl+C or Ctrl+X without a selection) paste as new lines below the
## caret's line.
##
## In Changes' All files mode every card has one, on its card's `slot`; the
## session's one draft edits one card at a time. Putting the caret in a
## card takes the draft (`RepoSession.draft_begin`); while another card
## holds unsaved edits, `ask_leave` asks about them first (Save / Discard /
## Cancel), and the caret lands only after Save or Discard. Up on the
## file's first line and Down on its last go on into the neighbouring card
## (`cross_host`).
##
## Keys: characters, Enter (keeping the line's indent), Tab and Shift+Tab
## (indent and outdent the selected lines), Backspace and Delete (with Ctrl,
## by words), the arrows (Ctrl by words; Shift extends), Home (the indent,
## then the line's start), End, Page Up/Down, Ctrl+Home/End, Ctrl+Up/Down
## (the next or previous change), Alt+Up/Down (move the lines), Ctrl+A,
## Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+Z, Ctrl+Y (or Ctrl+Shift+Z) and Ctrl+S.

const TAB_WIDTH: int = 4
## How long an edit's caret waits for its rows before it shows anyway (s).
const ROWS_WAIT_SEC: float = 0.3
## How often keys held for a draft being read check it, and how long they
## wait at most.
const HOLD_POLL_SEC: float = 0.02
const HOLD_LIMIT_MSEC: int = 5000

## Puts text on the clipboard; tests replace both to see what was copied.
static var clipboard_set: Callable = func(text: String) -> void: DisplayServer.clipboard_set(text)
static var clipboard_get: Callable = func() -> String: return DisplayServer.clipboard_get()
## The text the last copy without a selection put on the clipboard (whole
## lines); pasting it again inserts it below the caret's line.
static var _line_copy: String = ""

var session: RepoSession = null
## The diff slot whose file the keys edit: `changes` (One file), or an All
## files card's (`DiffStream` sets it as its panel shows a card).
var slot: String = "changes"
## Asks about another card's unsaved edits before this card takes the
## draft: called with `(proceed, cancelled)`, it runs one of them once
## answered (`UnsavedEdits.leave`). Unset in One file.
var ask_leave: Callable = Callable()
## Up on the file's first line or Down on its last: called with `(forward,
## column)` to go on into the neighbouring card at that display column.
## Unset: the caret goes to the line's start or end.
var cross_host: Callable = Callable()
var _view: DiffView = null
var _active: bool = false
var _caret: Vector2i = Vector2i(-1, -1)
var _anchor: Vector2i = Vector2i(-1, -1)
## The column Up and Down keep to across shorter lines (-1: the caret's).
var _goal: int = -1
## An edit was made: the rows show it on the next reload.
var _stale: bool = false
var _stale_since: int = 0
## Edits wait for the draft to load: their caret comes with its status.
var _awaiting: bool = false
## Scroll to the caret when it next shows.
var _scroll: bool = false
## The hidden line whose gap was asked to open.
var _opening: int = -1
## The selection is being set from here.
var _own: bool = false
## Another card's unsaved edits are being asked about.
var _claiming: bool = false
## Keys pressed while the draft is still being read (a card just taken):
## replayed in order once it is, so End, the arrows and typed characters
## act on the file's text.
var _held: Array[InputEventKey] = []
var _held_since: int = 0


func _init(view: DiffView) -> void:
	_view = view
	_view.selection_changed.connect(_on_selection_changed)


## Whether keys edit the file (a text caret is on one of its lines).
func is_active() -> bool:
	return _active


## The caret's draft position, or (-1, -1) when not editing.
func caret() -> Vector2i:
	return _caret if _active else Vector2i(-1, -1)


## The other end of the selection (the caret itself without one).
func anchor() -> Vector2i:
	return _anchor if _active else Vector2i(-1, -1)


func has_range() -> bool:
	return _active and _anchor != _caret


## Whether the shown file can be edited: the draft is its (`slot`'s) and is
## read or reading. Never on an SSH host (docs/SSH.md): its files are
## read-only there.
func editable() -> bool:
	if session == null or session.is_ssh():
		return false
	var status: Dictionary = session.draft_status()
	return String(status.get("slot", "")) == slot \
			and (bool(status.get("ready", false)) or bool(status.get("loading", false))) \
			and String(status.get("error", "")).is_empty()


## Whether keys would edit this slot's file once it takes the draft (an All
## files card or Search's preview that can be typed in, or the Changes diff
## after either held it; the draft elsewhere or nowhere).
func can_take() -> bool:
	return session != null and not session.is_ssh() and not editable() and session.draft_editable(slot)


## Whether typing would edit this file but its repository is on an SSH host
## (the path's tooltip says it is read-only).
func read_only_here() -> bool:
	return session != null and session.is_ssh()


## Whether another card's unsaved edits are being asked about before this
## one takes the draft.
func is_claiming() -> bool:
	return _claiming


## Forgets the caret (its panel shows another card now).
func reset() -> void:
	_held.clear()
	_active = false
	_stale = false
	_awaiting = false
	_claiming = false
	_goal = -1


## Arrives from the neighbouring card: the caret on the first line the rows
## show (the last with `last`), at display column `column`, once this card
## holds the draft (asking about another card's unsaved edits first).
func arrive(last: bool, column: int) -> void:
	_take(func() -> void:
		var count: int = _view.row_count()
		var row: int = _prev_editable(count - 1) if last else _next_editable(0)
		if row < 0 or row >= count:
			return
		var line: int = _view.editable_line(row)
		_caret = Vector2i(line, _snap(line, column))
		_anchor = _caret
		_goal = column
		_active = true
		_scroll = true
		_show())


## Puts the caret at draft position `at` (back to this card after Cancel).
func place(at: Vector2i) -> void:
	if not editable():
		return
	var lines: int = _lines()
	_caret = _clamped(at, lines) if lines > 0 else at
	_anchor = _caret
	_goal = -1
	_active = true
	_scroll = true
	_show()


## Shows the caret again, scrolled into view.
func reveal() -> void:
	_scroll = true
	_show()


## Runs `then` once this card's file holds the draft (Find's Replace in a
## card), asking about another card's unsaved edits first.
func claim(then: Callable) -> void:
	_take(then)


## Runs `then` once this card's file holds the draft: at once when it does
## or can take it, else after the question about another card's unsaved
## edits is answered Save or Discard (nothing on Cancel).
func _take(then: Callable) -> void:
	if editable():
		then.call()
		return
	if _claiming or session == null:
		return
	if session.draft_begin(slot):
		then.call()
		return
	if not ask_leave.is_valid() or not bool(session.draft_status().get("dirty", false)) \
			or not session.draft_editable(slot):
		return
	_claiming = true
	ask_leave.call(func() -> void:
		_claiming = false
		if session != null and session.draft_begin(slot):
			then.call(),
	func() -> void:
		_claiming = false)


## Leaves the text: the caret's line is selected, and the diff's keys work.
func stop() -> void:
	if not _active:
		return
	_active = false
	var row: int = _row_of(_caret.x)
	if row >= 0:
		_view.select_only(row)


## The mouse selected text (a click, a drag, a double or triple click): edit
## there when it is on the file's lines.
func pointer_selected() -> void:
	if _view.selection_side() != _view.edit_side():
		_active = false
		return
	if not editable():
		_active = false
		if not can_take() or _view.editable_line(_view.selection_caret().x) < 0:
			return
		# Takes the draft first (asking about another card's unsaved
		# edits), then puts the caret where the mouse did.
		var side: int = _view.selection_side()
		var sel_from: Vector2i = _view.selection_anchor()
		var sel_to: Vector2i = _view.selection_caret()
		_take(func() -> void:
			_view.set_text_selection(sel_from, sel_to, false, side)
			if editable():
				pointer_selected())
		return
	var to: Vector2i = _view.selection_caret()
	var from: Vector2i = _view.selection_anchor()
	var line: int = _view.editable_line(to.x)
	if line < 0:
		_active = false
		return
	_caret = Vector2i(line, _snap(line, _view.file_column(to.x, to.y)))
	if from == to:
		_anchor = _caret
	else:
		var from_line: int = _view.editable_line(from.x)
		if from_line >= 0:
			_anchor = Vector2i(from_line, _snap(from_line, _view.file_column(from.x, from.y)))
		else:
			_anchor = _nearest_line(from.x, from.x < to.x)
	_active = true
	_goal = -1
	_view.place_caret(_view.text_column(to.x, _caret.y))


## The view's rows were read again (`keep`: the same file).
func rows_changed(keep: bool) -> void:
	if not keep or not editable():
		_active = false
		_stale = false
		_awaiting = false
		return
	if not _active:
		return
	if _awaiting:
		var status: Dictionary = session.draft_status()
		if not bool(status.get("ready", false)):
			return
		_awaiting = false
		var queued: Vector2i = status.get("caret", Vector2i(-1, -1))
		if queued.x >= 0:
			_caret = queued
			_anchor = queued
	_stale = false
	var lines: int = _lines()
	if lines > 0:
		_caret = _clamped(_caret, lines)
		_anchor = _clamped(_anchor, lines)
	_show()


## Copies the selection, or the caret's line whole; false when not editing.
func copy() -> bool:
	if not _active:
		return false
	if has_range():
		var ends: Array[Vector2i] = _ordered()
		_line_copy = ""
		clipboard_set.call(session.draft_range_text(ends[0], ends[1]))
	else:
		_line_copy = _text(_caret.x) + "\n"
		clipboard_set.call(_line_copy)
	return true


## Selects the whole file.
func select_all() -> void:
	var lines: int = _lines()
	if not _active or lines == 0:
		return
	_anchor = Vector2i(0, 0)
	_caret = Vector2i(lines - 1, _width(lines - 1))
	_show()


## Whether `key` edits or moves the caret (so it waits for the draft to be
## read rather than going to the app's shortcuts).
static func _holds(key: InputEventKey) -> bool:
	if key.unicode >= 32 and key.unicode != 127:
		return true
	if key.keycode in [KEY_LEFT, KEY_RIGHT, KEY_UP, KEY_DOWN, KEY_HOME, KEY_END, KEY_PAGEUP, KEY_PAGEDOWN,
			KEY_BACKSPACE, KEY_DELETE, KEY_ENTER, KEY_KP_ENTER, KEY_TAB]:
		return true
	return key.is_command_or_control_pressed() and key.keycode in [KEY_Z, KEY_Y, KEY_X, KEY_V, KEY_A, KEY_C, KEY_K]


func _hold(key: InputEventKey) -> void:
	if _held.is_empty():
		_held_since = Time.get_ticks_msec()
		_poll_held_later()
	_held.append(key.duplicate() as InputEventKey)


func _poll_held_later() -> void:
	if _view.is_inside_tree():
		_view.get_tree().create_timer(HOLD_POLL_SEC).timeout.connect(_poll_held)


## Replays the held keys once the draft is read (drops them after
## `HOLD_LIMIT_MSEC`, or when the caret left the file).
func _poll_held() -> void:
	if _held.is_empty():
		return
	if not _active or session == null or not editable() \
			or Time.get_ticks_msec() - _held_since > HOLD_LIMIT_MSEC:
		_held.clear()
		return
	if not bool(session.draft_status().get("ready", false)):
		_poll_held_later()
		return
	var keys: Array[InputEventKey] = _held.duplicate()
	_held.clear()
	for key: InputEventKey in keys:
		handle_key(key)


## Handles a key while editing; false leaves it to the diff.
func handle_key(key: InputEventKey) -> bool:
	if not _active or not key.pressed:
		return false
	if not editable():
		# The draft went to another card.
		_active = false
		_held.clear()
		return false
	if _holds(key) and (not _held.is_empty() or not bool(session.draft_status().get("ready", false))):
		_hold(key)
		return true
	var ctrl: bool = key.is_command_or_control_pressed()
	var shift: bool = key.shift_pressed
	var alt: bool = key.alt_pressed
	if ctrl and shift and not alt and key.keycode == KEY_K:
		_delete_lines()
		return true
	if ctrl and not alt:
		match key.keycode:
			KEY_S:
				# Ctrl+S is the Save file action's (it asks first when the
				# file changed on disk).
				return false
			KEY_Z:
				_edited(session.draft_undo(shift))
				return true
			KEY_Y:
				_edited(session.draft_undo(true))
				return true
			KEY_A:
				select_all()
				return true
			KEY_C:
				copy()
				return true
			KEY_X:
				_cut()
				return true
			KEY_V:
				_paste()
				return true
			KEY_UP, KEY_DOWN:
				_jump_to_change(key.keycode == KEY_DOWN)
				return true
	if alt and not ctrl and key.keycode in [KEY_UP, KEY_DOWN]:
		if shift:
			_duplicate_lines(key.keycode == KEY_UP)
		else:
			_move_lines(key.keycode == KEY_UP)
		return true
	if alt:
		return _type(key)
	match key.keycode:
		KEY_ESCAPE:
			if has_range():
				_anchor = _caret
				_show()
			else:
				stop()
			return true
		KEY_BACKSPACE, KEY_DELETE:
			var forward: bool = key.keycode == KEY_DELETE
			if has_range():
				var ends: Array[Vector2i] = _ordered()
				_replace(ends[0], ends[1], "", "delete")
			else:
				_edited(session.draft_delete(_caret, forward, ctrl))
			return true
		KEY_ENTER, KEY_KP_ENTER:
			if ctrl:
				return false
			_new_line()
			return true
		KEY_TAB:
			if ctrl:
				return false
			_tab(shift)
			return true
		KEY_LEFT, KEY_RIGHT:
			var forward: bool = key.keycode == KEY_RIGHT
			if has_range() and not shift and not ctrl:
				var ends: Array[Vector2i] = _ordered()
				_move(ends[1] if forward else ends[0], false)
			else:
				_move(_step(_caret, forward, ctrl), shift)
			return true
		KEY_UP, KEY_DOWN:
			_vertical(1 if key.keycode == KEY_DOWN else -1, shift)
			return true
		KEY_PAGEUP, KEY_PAGEDOWN:
			_page(key.keycode == KEY_PAGEDOWN, shift)
			return true
		KEY_HOME:
			if ctrl:
				_to_end_row(false, shift)
			else:
				_move(Vector2i(_caret.x, _home_column()), shift)
			return true
		KEY_END:
			if ctrl:
				_to_end_row(true, shift)
			else:
				_move(Vector2i(_caret.x, _width(_caret.x)), shift)
			return true
	if ctrl:
		return false
	return _type(key)


# --- Edits ----------------------------------------------------------------------


## Types the key's character (AltGr's too, which arrives as Ctrl+Alt).
func _type(key: InputEventKey) -> bool:
	if key.unicode < 32 or key.unicode == 127:
		return false
	if key.is_command_or_control_pressed() != key.alt_pressed:
		return false
	var ends: Array[Vector2i] = _ordered()
	_replace(ends[0], ends[1], String.chr(key.unicode), "type")
	return true


func _replace(from: Vector2i, to: Vector2i, text: String, kind: String) -> void:
	_edited(session.draft_replace(from, to, text, kind))


## An edit returned `result`, the caret after it: (-1, -1) when nothing
## changed, or while the draft loads (then the caret comes with its status).
func _edited(result: Vector2i) -> void:
	if result.x >= 0:
		_caret = result
		_anchor = result
	elif bool(session.draft_status().get("ready", false)):
		return
	else:
		_awaiting = true
	_goal = -1
	_stale = true
	_scroll = true
	_stale_since = Time.get_ticks_msec()
	if _view.is_inside_tree():
		_view.get_tree().create_timer(ROWS_WAIT_SEC).timeout.connect(_rows_late)


## The rows did not reload after an edit (the diff came out the same).
func _rows_late() -> void:
	if _stale and not _awaiting and Time.get_ticks_msec() - _stale_since >= int(ROWS_WAIT_SEC * 1000.0) - 20:
		_stale = false
		_show()


## Enter: a new line with the indent of the line it breaks.
func _new_line() -> void:
	var ends: Array[Vector2i] = _ordered()
	var text: String = _text(ends[0].x)
	var stops: PackedInt32Array = _stops(text)
	var at: int = _index(stops, ends[0].y)
	var indent: int = 0
	while indent < mini(at, text.length()) and text[indent] in [" ", "\t"]:
		indent += 1
	_replace(ends[0], ends[1], "\n" + text.substr(0, indent), "type")


## Tab: indents the selected lines when the selection spans lines, else
## types an indent (to the next stop when the file indents with spaces).
## Shift+Tab outdents the caret's or the selected lines.
func _tab(outdent: bool) -> void:
	var ends: Array[Vector2i] = _ordered()
	if outdent or ends[0].x != ends[1].x:
		var first: int = ends[0].x
		var last: int = ends[1].x
		if last > first and ends[1].y == 0:
			last -= 1
		var spans: bool = has_range()
		var anchor_width: int = _width(_anchor.x)
		var anchor_column: int = _anchor.y
		var anchor_line: int = _anchor.x
		_edited(session.draft_indent(first, last, outdent, _caret))
		if spans and not _awaiting:
			_anchor = Vector2i(anchor_line, maxi(0, anchor_column + _width(anchor_line) - anchor_width))
		return
	var unit: String = String(session.draft_status().get("indent_unit", "\t"))
	var text: String = "\t"
	if unit != "\t" and not unit.is_empty():
		text = " ".repeat(unit.length() - ends[0].y % unit.length())
	_replace(ends[0], ends[1], text, "type")


## The caret's line, or the lines the selection touches (one that ends at
## a line's start leaves that line out): `[first, last]`.
func _touched_lines() -> Vector2i:
	var ends: Array[Vector2i] = _ordered()
	var first: int = ends[0].x
	var last: int = ends[1].x
	if last > first and ends[1].y == 0:
		last -= 1
	return Vector2i(first, last)


## Alt+Up/Down: the caret's or the selected lines move one line.
func _move_lines(up: bool) -> void:
	var lines: Vector2i = _touched_lines()
	var first: int = lines.x
	var last: int = lines.y
	var kept: Vector2i = _anchor
	var spans: bool = has_range()
	_edited(session.draft_move_lines(first, last, up, _caret))
	if spans and not _awaiting and _caret.x >= 0:
		_anchor = Vector2i(kept.x + (-1 if up else 1), kept.y)


## Shift+Alt+Up/Down: the caret's or the selected lines are copied; Down
## moves the caret and the selection onto the copy, Up leaves them on the
## upper one.
func _duplicate_lines(up: bool) -> void:
	var lines: Vector2i = _touched_lines()
	var kept: Vector2i = _anchor
	var spans: bool = has_range()
	_edited(session.draft_duplicate_lines(lines.x, lines.y, up, _caret))
	if spans and not _awaiting and _caret.x >= 0:
		_anchor = Vector2i(kept.x + (0 if up else lines.y - lines.x + 1), kept.y)


## Ctrl+Shift+K: the caret's line, or every line the selection touches, goes
## whole; the clipboard is left alone.
func _delete_lines() -> void:
	var lines: Vector2i = _touched_lines()
	_edited(session.draft_delete_lines(lines.x, lines.y, _caret))


## Ctrl+X: the selection, or the caret's line whole.
func _cut() -> void:
	copy()
	if has_range():
		var ends: Array[Vector2i] = _ordered()
		_replace(ends[0], ends[1], "", "cut")
		return
	var line: int = _caret.x
	var lines: int = _lines()
	if line + 1 < lines:
		_replace(Vector2i(line, 0), Vector2i(line + 1, 0), "", "cut")
	elif line > 0:
		_replace(Vector2i(line - 1, _width(line - 1)), Vector2i(line, _width(line)), "", "cut")
	else:
		_replace(Vector2i(line, 0), Vector2i(line, _width(line)), "", "cut")


## Ctrl+V: over the selection, or below the caret's line when the clipboard
## holds lines copied whole.
func _paste() -> void:
	var text: String = String(clipboard_get.call()).replace("\r\n", "\n")
	if text.is_empty():
		return
	if not has_range() and not _line_copy.is_empty() and text == _line_copy:
		_edited(session.draft_paste_lines(_caret, text))
		return
	var ends: Array[Vector2i] = _ordered()
	_replace(ends[0], ends[1], text, "paste")


# --- Moves ----------------------------------------------------------------------


## Puts the caret at `to` (Shift: the selection grows to it).
func _move(to: Vector2i, extend: bool, keep_goal: bool = false) -> void:
	_caret = to
	if not extend:
		_anchor = to
	if not keep_goal:
		_goal = -1
	_scroll = true
	_show()


## The caret one character (or with `word`, one word) left or right of
## `at`, across line ends.
func _step(at: Vector2i, forward: bool, word: bool) -> Vector2i:
	var text: String = _text(at.x)
	var stops: PackedInt32Array = _stops(text)
	var i: int = _index(stops, at.y)
	var length: int = text.length()
	if forward:
		if i >= length:
			var next: int = _skip_blocks(at.x + 1, true)
			return Vector2i(next, 0) if next >= 0 and next < _lines() else at
		if not word:
			return Vector2i(at.x, stops[i + 1])
		while i < length and _class(text[i]) == 0:
			i += 1
		if i < length:
			var kind: int = _class(text[i])
			while i < length and _class(text[i]) == kind:
				i += 1
		return Vector2i(at.x, stops[i])
	if i <= 0:
		var previous: int = _skip_blocks(at.x - 1, false) if at.x > 0 else -1
		return Vector2i(previous, _width(previous)) if previous >= 0 else at
	if not word:
		return Vector2i(at.x, stops[i - 1])
	while i > 0 and _class(text[i - 1]) == 0:
		i -= 1
	if i > 0:
		var kind: int = _class(text[i - 1])
		while i > 0 and _class(text[i - 1]) == kind:
			i -= 1
	return Vector2i(at.x, stops[i])


## Up or Down `delta` lines, keeping the column Up and Down started from.
func _vertical(delta: int, extend: bool) -> void:
	if _goal < 0:
		_goal = _caret.y
	var lines: int = _lines()
	if cross_host.is_valid() and not extend and lines > 0 \
			and (_caret.x + delta < 0 or _caret.x + delta >= lines):
		# Past the file's first or last line: on into the next card.
		cross_host.call(delta > 0, _goal)
		return
	var line: int = clampi(_caret.x + delta, 0, maxi(0, _lines() - 1))
	var past: int = _skip_blocks(line, delta > 0)
	line = past if past >= 0 else _caret.x
	if line == _caret.x:
		_move(Vector2i(line, 0 if delta < 0 else _width(line)), extend)
		return
	_move(Vector2i(line, _snap(line, _goal)), extend, true)


## Page Up/Down: a screen of rows, onto the file's nearest line there (the
## gaps between stay closed).
func _page(down: bool, extend: bool) -> void:
	var row: int = _row_of(_caret.x)
	if row < 0:
		return
	var page: int = maxi(1, int(_view.size.y / _view.row_height()) - 1)
	var target: int = clampi(row + (page if down else -page), 0, _view.row_count() - 1)
	var found: int = _next_editable(target) if down else _prev_editable(target)
	if found < 0 or found >= _view.row_count():
		found = _prev_editable(target) if down else _next_editable(target)
	if found < 0 or found >= _view.row_count():
		return
	if _goal < 0:
		_goal = _caret.y
	var line: int = _view.editable_line(found)
	_move(Vector2i(line, _snap(line, _goal)), extend, true)


## Ctrl+Home/End: the first or last line the diff shows.
func _to_end_row(last: bool, extend: bool) -> void:
	var count: int = _view.row_count()
	var found: int = _prev_editable(count - 1) if last else _next_editable(0)
	if found < 0 or found >= count:
		return
	var line: int = _view.editable_line(found)
	_move(Vector2i(line, _width(line) if last else 0), extend)


## Ctrl+Up/Down: the first line of the previous or next change, centred.
func _jump_to_change(forward: bool) -> void:
	var row: int = _row_of(_caret.x)
	if row < 0 or not _view.change_source.is_valid():
		return
	var target: int = int(_view.change_source.call(_view.side_by_side, row, forward))
	var count: int = _view.row_count()
	if target < 0 or target >= count:
		return
	var found: int = _next_editable(target)
	if found >= count:
		found = _prev_editable(target)
	if found < 0:
		return
	_caret = Vector2i(_view.editable_line(found), 0)
	_anchor = _caret
	_goal = -1
	_scroll = false
	_show()
	_view.ease_to_offset(found * _view.row_height() - (_view.size.y - _view.row_height()) / 2.0)


## Home: the line's indent, or its start when the caret is there already.
func _home_column() -> int:
	var text: String = _text(_caret.x)
	var indent: int = 0
	while indent < text.length() and text[indent] in [" ", "\t"]:
		indent += 1
	var column: int = _stops(text)[indent]
	return 0 if _caret.y == column else column


# --- Showing --------------------------------------------------------------------


## Shows the caret and the selection on the rows, opening the gap that
## hides the caret's line.
func _show() -> void:
	if not _active or _stale:
		return
	var row: int = _row_of(_caret.x)
	if row < 0:
		_open_gap(_caret.x)
		return
	_opening = -1
	var from: Vector2i = Vector2i(row, _view.text_column(row, _caret.y))
	if _anchor != _caret:
		var anchor_row: int = row if _anchor.x == _caret.x else _row_of(_anchor.x)
		if anchor_row >= 0:
			from = Vector2i(anchor_row, _view.text_column(anchor_row, _anchor.y))
		elif _anchor.x < _caret.x:
			from = Vector2i(_next_editable(_lower_row(_anchor.x)), 0)
		else:
			from = Vector2i(_prev_editable(_lower_row(_anchor.x) - 1), 1 << 20)
	_own = true
	_view.set_text_selection(from, Vector2i(row, _view.text_column(row, _caret.y)), _scroll)
	_own = false
	_scroll = false


## Opens the gap that hides `line`: by a step when it is next to a shown
## line, else whole.
func _open_gap(line: int) -> void:
	if _opening == line:
		return
	var count: int = _view.row_count()
	var after: int = _next_editable(_lower_row(line))
	var before: int = _prev_editable(after - 1)
	var how: String = "all"
	if before >= 0 and line == _view.editable_line(before) + 1:
		how = "down"
	elif after < count and line == _view.editable_line(after) - 1:
		how = "up"
	for row: int in range(before + 1, mini(after, count)):
		var expand: String = _view.row_expanders(row)
		if expand.is_empty():
			continue
		var buttons: Array = DiffView.EXPANDERS.get(expand, [])
		_opening = line
		if buttons.has(how):
			_view.press_expander(row, how)
		elif buttons.size() == 1:
			_view.press_expander(row, String(buttons[0]))
		else:
			_view.expand_gap(_view.row_gap(row))
		return
	# Nothing opens it: stay on the nearest shown line.
	var nearest: int = before if before >= 0 else after
	if nearest >= 0 and nearest < count:
		_caret = Vector2i(_view.editable_line(nearest), 0)
		_anchor = _caret
		_show()


## The row showing draft line `line`, or -1 when no row does.
## The row showing draft line `line`, or -1 when no row does (in a folded
## gap, or a conflict block's).
func row_of(line: int) -> int:
	return _row_of(line)


func _row_of(line: int) -> int:
	if line < 0:
		return -1
	var row: int = _next_editable(_lower_row(line))
	return row if row < _view.row_count() and _view.editable_line(row) == line else -1


## `line`, or in the resolver, where a conflict block's lines have no row
## (they stay as git wrote them), the nearest line past its block going
## `down` (or up); -1 when there is none.
func _skip_blocks(line: int, down: bool) -> int:
	if _view.block_count <= 0 or _row_of(line) >= 0:
		return line
	var low: int = _lower_row(line)
	var row: int = _next_editable(low) if down else _prev_editable(low - 1)
	return _view.editable_line(row) if row >= 0 and row < _view.row_count() else -1


## The first row from which the next line of the file is `line` or later
## (the rows show the file's lines in order).
func _lower_row(line: int) -> int:
	var low: int = 0
	var high: int = _view.row_count()
	while low < high:
		var middle: int = (low + high) >> 1
		var found: int = _next_editable(middle, high)
		if found < high and _view.editable_line(found) < line:
			low = found + 1
		else:
			high = middle
	return low


## The first row at or after `row` (before `end`) showing a line of the
## file, or `end` (the row count) when none does.
func _next_editable(row: int, end: int = -1) -> int:
	var limit: int = _view.row_count() if end < 0 else end
	var at: int = maxi(row, 0)
	while at < limit and _view.editable_line(at) < 0:
		at += 1
	return at


## The last row at or before `row` showing a line of the file, or -1.
func _prev_editable(row: int) -> int:
	var at: int = mini(row, _view.row_count() - 1)
	while at >= 0 and _view.editable_line(at) < 0:
		at -= 1
	return at


## The nearest line of the file from `row` towards the caret: its start
## going down, its end going up.
func _nearest_line(row: int, down: bool) -> Vector2i:
	var found: int = _next_editable(row) if down else _prev_editable(row)
	var line: int = _view.editable_line(found)
	if line < 0:
		return _caret
	return Vector2i(line, 0) if down else Vector2i(line, _width(line))


func _on_selection_changed() -> void:
	if not _own and not _view.is_reloading():
		_active = false


# --- Text -----------------------------------------------------------------------


func _lines() -> int:
	return int(session.draft_status().get("lines", 0)) if session != null else 0


func _text(line: int) -> String:
	return session.draft_line_text(line) if session != null and line >= 0 else ""


func _width(line: int) -> int:
	var stops: PackedInt32Array = _stops(_text(line))
	return stops[stops.size() - 1]


## `column` on `line`, moved to the nearest character boundary (out of a
## tab's columns).
func _snap(line: int, column: int) -> int:
	if session == null or not bool(session.draft_status().get("ready", false)):
		return column
	var stops: PackedInt32Array = _stops(_text(line))
	return stops[_index(stops, column)]


func _clamped(at: Vector2i, lines: int) -> Vector2i:
	var line: int = clampi(at.x, 0, lines - 1)
	return Vector2i(line, clampi(at.y, 0, _width(line)))


func _ordered() -> Array[Vector2i]:
	if _anchor.x < _caret.x or (_anchor.x == _caret.x and _anchor.y <= _caret.y):
		return [_anchor, _caret]
	return [_caret, _anchor]


## The display column of each character boundary of `text`: 0, then after
## each character (a tab reaches the next multiple of `TAB_WIDTH`).
static func _stops(text: String) -> PackedInt32Array:
	var stops: PackedInt32Array = PackedInt32Array([0])
	var column: int = 0
	for ch: String in text:
		column += TAB_WIDTH - column % TAB_WIDTH if ch == "\t" else 1
		stops.append(column)
	return stops


## The boundary nearest display column `column` (the left one on a tie).
static func _index(stops: PackedInt32Array, column: int) -> int:
	var i: int = stops.bsearch(column)
	if i >= stops.size():
		return stops.size() - 1
	if stops[i] == column or i == 0:
		return i
	return i if stops[i] - column < column - stops[i - 1] else i - 1


## 0 = space, 1 = word character, 2 = anything else.
static func _class(c: String) -> int:
	if c == " " or c == "\t":
		return 0
	if c == "_" or c.is_valid_int() or c.is_valid_unicode_identifier():
		return 1
	return 2
