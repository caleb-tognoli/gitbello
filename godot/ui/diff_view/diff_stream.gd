class_name DiffStream
extends Control
## All files mode (docs/DIFF_VIEW.md): every file of a list (`host`:
## History's commit, Compare's comparison, a shelf) one after another in one
## scroll, each a card that is the same `DiffPanel` one-file mode shows, on
## its stream slot (`"<host>#<generation>:<file>"`,
## `RepoSession.stream_entries`). Folded
## files groups show as the file list's group row with a divider; a closed
## group's files are not in the scroll.
##
## Virtualized: only the cards on screen have a panel, from a small pool,
## and only the rows around the view load (`set_stream_window`). A card is
## as tall as its header plus its body: its rows (side by side or not, an
## estimate until it loads), its image at 100% (at least `image_min_height`,
## at most the view), its Markdown preview or a message. A panel covers
## only the part of its card on screen, its header pinned at the top while
## the card scrolls under it (pushed up by the next card): the lines' view
## is driven to the right offset (`VirtualList.drive_scroll_offset`), other
## bodies are laid out whole and moved up (`DiffPanel.set_card_slice`). A
## card whose height changes (its old side arrives, Whole file, a mode)
## keeps the card at the top of the view where it was.
##
## Inside a card the wheel scrolls the stream (Ctrl+wheel zooms an image),
## Up and Down go on into the neighbouring cards, and asking to show rows
## scrolls the stream.
##
## Its scroll column is a `StreamStrip` (the whole stream's marks, a notch
## at each file's start). Its Find bar (`StreamFind`) and `step_change` (F7)
## go across files: a step into a card that is collapsed, in a closed
## Folded files group or not loaded yet reveals it, scrolls to it and waits
## for its diff (`when_card_ready`), dropped when the commit or the mode
## changes, the stream hides, or `cancel_pending`.

## The entry under the sticky header changed (`top_entry`).
signal top_changed(entry: int)
## The entries were read again; `fresh` when they are another commit's or
## the mode just switched on (the scroll went back to the top).
signal entries_read(fresh: bool)
## A group row was clicked: open or close group `name`.
signal group_toggle_requested(name: String, open: bool)
## A card's header was right-clicked at `at` (screen).
signal header_menu_requested(file: int, path: String, at: Vector2)
## A card's lines were right-clicked at `at` (screen).
signal diff_menu_requested(panel: DiffPanel, at: Vector2)
## Left at the first column of a card's lines: back to the file list.
signal left_requested()
## A Markdown preview's link to another file of the repository.
signal file_link_requested(path: String)

const THEME_TYPE: StringName = &"DiffStream"
const PANEL: PackedScene = preload("res://ui/diff_view/diff_panel.tscn")
## Panels kept beyond those on screen.
const SPARE_PANELS: int = 1

var session: RepoSession = null:
	set = set_session
## Whose list the cards are (`RepoSession.set_stream`): `commit` (History),
## `compare` or `shelf`. Set before the session.
var host: String = "commit"
## The file selected in the file list (-1: none): the card the diff actions
## act on while no card holds the focus, when it is on screen (the last
## cards never reach the top).
var selected_file: int = -1

## Every entry (`stream_entries`): files and group headers.
var _entries: Array[Dictionary] = []
## Each entry's top from the stream's top (one more: the total height).
var _tops: PackedFloat64Array = PackedFloat64Array([0.0])
## Entry index by file index, file index by path.
var _entry_of: Dictionary[int, int] = {}
var _file_of_path: Dictionary[String, int] = {}
## Measured body heights of image and preview cards, by file.
var _measured: Dictionary[int, float] = {}
## Files whose lines are wider than the view: room for the sideways bar
## under their last line (`DiffPanel.card_bar_room`).
var _bar_room: Dictionary[int, float] = {}
var _generation: int = -1
var _offset: float = 0.0
## The entry `scroll_to_entry` put at the top while the scroll could not
## reach it yet (cards below it still estimates, as a shelf's are): its
## top follows the heights as they load, until reached or scrolled away.
var _wanted_entry: int = -1
var _strip: StreamStrip = StreamStrip.new()
var _find: StreamFind = StreamFind.new()
## A step waiting for a card: `{generation, file, action, change}` (with
## `change`, it waits for the card's next change too, a gap opening).
var _pending: Dictionary = {}
## The last F7 stop: `{file, row, block, offset}` (row -1 a card's top,
## block a Markdown preview's changed block, -1 none).
var _change_stop: Dictionary = {}
## The Find bar's current match `(row, side, start, end)` in file
## `_find_file`'s card.
var _find_file: int = -1
var _find_current: Vector4i = Vector4i(-1, 0, 0, 0)
## Panels showing an entry, by entry index; the free ones.
var _shown: Dictionary[int, DiffPanel] = {}
var _free: Array[DiffPanel] = []
## What each panel shows: `{file, slot, generation}`.
var _card_of: Dictionary[DiffPanel, Dictionary] = {}
var _panel_count: int = 0
var _peak_panels: int = 0
var _header_height: float = 0.0
var _row_height: float = 20.0
var _group_height: float = 24.0
var _window: Vector2i = Vector2i(-1, -1)
var _top_entry: int = -1
var _laying_out: bool = false
var _layout_queued: bool = false
var _painter: FileRowPainter = FileRowPainter.new()
## Sizes an image card's body without a panel.
var _image_meter: ImageDiffView = ImageDiffView.new()
## Time spent making panels (microseconds), for the numbers in docs/perf.md.
var _make_usec: int = 0


func _init() -> void:
	add_to_group(ThemeManager.CODE_GROUP)
	clip_contents = true
	focus_mode = Control.FOCUS_NONE


func _ready() -> void:
	add_to_group(DiffPanel.MODE_LISTENERS)
	_strip.stream = self
	add_child(_strip, false, Node.INTERNAL_MODE_BACK)
	_strip.set_anchors_preset(Control.PRESET_RIGHT_WIDE)
	_find.setup_stream(self)
	add_child(_find, false, Node.INTERNAL_MODE_BACK)
	_image_meter.hide()
	add_child(_image_meter, false, Node.INTERNAL_MODE_FRONT)
	resized.connect(func() -> void: _remeasure_all())
	_apply_theme()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_apply_theme()
		_remeasure_all()
	elif what == NOTIFICATION_DRAW:
		_draw_rows()
	elif what == NOTIFICATION_VISIBILITY_CHANGED and not is_visible_in_tree():
		cancel_pending()
		_find.close()


func set_session(value: RepoSession) -> void:
	if session != null and session.stream_changed.is_connected(_on_stream_changed):
		session.stream_changed.disconnect(_on_stream_changed)
		session.stream_find_changed.disconnect(_on_find_changed)
	_find.close()
	session = value
	_reset()
	if session != null:
		session.stream_changed.connect(_on_stream_changed)
		session.stream_find_changed.connect(_on_find_changed)


## Reads every entry again (the mode just switched on).
func reload() -> void:
	_on_stream_changed(host, -1)


# --- Queries ----------------------------------------------------------------


func entry_count() -> int:
	return _entries.size()


func entry(index: int) -> Dictionary:
	return _entries[index] if index >= 0 and index < _entries.size() else {}


## The file index of `path` in the stream, or -1.
func file_of_path(path: String) -> int:
	return _file_of_path.get(path, -1)


## The entry of group `group`'s row, or -1.
func group_entry(group: String) -> int:
	for index: int in _entries.size():
		if String(_entries[index].get("kind", "")) == "group" and String(_entries[index].get("name", "")) == group:
			return index
	return -1


## The entry of file `file`, or -1 (its group is closed).
func entry_of_file(file: int) -> int:
	return _entry_of.get(file, -1)


## Where entry `index` starts, from the stream's top.
func entry_top(index: int) -> float:
	return _tops[clampi(index, 0, _tops.size() - 1)]


func entry_height(index: int) -> float:
	return _tops[index + 1] - _tops[index] if index >= 0 and index + 1 < _tops.size() else 0.0


func content_height() -> float:
	return _tops[_tops.size() - 1]


## Every entry's height as laid out (for the strip's overviews).
func entry_heights() -> PackedFloat64Array:
	var out: PackedFloat64Array = PackedFloat64Array()
	out.resize(_entries.size())
	for i: int in _entries.size():
		out[i] = _tops[i + 1] - _tops[i]
	return out


## A card header's height (a collapsed card's) and a line's.
func header_height() -> float:
	return _header_height


func row_height() -> float:
	return _row_height


## The scroll column.
func strip() -> StreamStrip:
	return _strip


## The Find bar across the stream's files.
func find_bar() -> StreamFind:
	return _find


## The generation of the cards shown (`RepoSession.stream_generation`).
func stream_generation() -> int:
	return _generation


func scroll_offset() -> float:
	return _offset


func max_scroll_offset() -> float:
	return maxf(0.0, content_height() - size.y)


func set_scroll_offset(offset: float) -> void:
	_wanted_entry = -1
	_offset = clampf(offset, 0.0, max_scroll_offset())
	_layout()


## The entry at `y` pixels from the stream's top (the last past the end).
func entry_at_offset(y: float) -> int:
	if _entries.is_empty():
		return -1
	var low: int = 0
	var high: int = _entries.size() - 1
	while low < high:
		var middle: int = (low + high + 1) >> 1
		if _tops[middle] <= y:
			low = middle
		else:
			high = middle - 1
	return low


## The entry under the sticky header: the card whose header shows at the
## top, or a group row there.
func top_entry() -> int:
	return entry_at_offset(_offset + _header_height / 2.0)


## The panel showing entry `index`, or null.
func panel_of_entry(index: int) -> DiffPanel:
	return _shown.get(index, null)


func panel_of_file(file: int) -> DiffPanel:
	return panel_of_entry(entry_of_file(file))


## The panels showing cards now, top to bottom.
func shown_panels() -> Array[DiffPanel]:
	var entries: Array[int] = _shown.keys()
	entries.sort()
	var out: Array[DiffPanel] = []
	for index: int in entries:
		out.append(_shown[index])
	return out


## Panels made so far that still exist (shown or free).
func pool_size() -> int:
	return _shown.size() + _free.size()


## The most panels there have been at once.
func peak_pool_size() -> int:
	return _peak_panels


## Panels made and the microseconds that took (docs/perf.md).
func panel_stats() -> Dictionary:
	return {"made": _panel_count, "usec": _make_usec, "peak": _peak_panels}


## The card the diff actions act on: the one holding the keyboard focus,
## else the selected file's when it is on screen, else the one under the
## sticky header; null on a group row.
func focused_panel() -> DiffPanel:
	var focus: Control = get_viewport().gui_get_focus_owner() if is_inside_tree() else null
	for panel: DiffPanel in _shown.values():
		if focus != null and panel.is_ancestor_of(focus):
			return panel
	var selected: DiffPanel = panel_of_file(selected_file) if selected_file >= 0 else null
	return selected if selected != null else panel_of_entry(top_entry())


## The file a panel shows (`-1` for none).
func file_of(panel: DiffPanel) -> int:
	return int(_card_of.get(panel, {}).get("file", -1))


## The slot a panel shows, `"commit#<generation>:<file>"`, or "".
func slot_of(panel: DiffPanel) -> String:
	return String(_card_of.get(panel, {}).get("slot", ""))


## The path of the file a panel shows, or "".
func path_of(panel: DiffPanel) -> String:
	return String(entry(entry_of_file(file_of(panel))).get("path", ""))


## The entry's top in the view (negative above it).
func entry_y(index: int) -> float:
	return entry_top(index) - _offset


# --- Moving -----------------------------------------------------------------


## Puts entry `index`'s top at the top of the view.
func scroll_to_entry(index: int) -> void:
	if index < 0 or index >= _entries.size():
		return
	set_scroll_offset(_tops[index])
	if _tops[index] > max_scroll_offset() + 0.5:
		_wanted_entry = index


func scroll_to_file(file: int) -> void:
	scroll_to_entry(entry_of_file(file))


## Puts the caret on file `file`'s first line (its card scrolled into view);
## false for a card without lines.
func focus_file(file: int, last: bool = false) -> bool:
	var index: int = entry_of_file(file)
	if index < 0 or not _has_lines(index):
		return false
	var row: int = -1 if last else 0
	_reveal_card_row(index, row)
	return true


func _has_lines(index: int) -> bool:
	var data: Dictionary = entry(index)
	if String(data.get("kind", "")) != "file" or bool(data.get("collapsed", false)):
		return false
	if String(data.get("state", "")) != "ready":
		return false
	return DiffPanel.body_kind(session.slot_diff_info(String(data["slot"]))) == "lines"


## Scrolls row `row` (-1: the last) of entry `index`'s lines into view and
## puts the caret on it.
func _reveal_card_row(index: int, row: int) -> void:
	var info: Dictionary = session.slot_diff_info(String(_entries[index]["slot"]))
	var rows: int = _line_rows(info)
	if rows <= 0:
		return
	var at: int = rows - 1 if row < 0 else mini(row, rows - 1)
	var top: float = _tops[index] + _header_height + at * _row_height
	_reveal(top, top + _row_height)
	var panel: DiffPanel = panel_of_entry(index)
	if panel != null:
		panel.view().grab_focus()
		panel.view().select_only(at)


## Scrolls so pixels `top..bottom` of the stream show under the sticky header.
func _reveal(top: float, bottom: float) -> void:
	if top < _offset + _header_height:
		set_scroll_offset(top - _header_height)
	elif bottom > _offset + size.y:
		set_scroll_offset(minf(bottom - size.y, top - _header_height))


## Up past a card's first line or Down past its last: the neighbouring
## open card with lines.
func _cross(panel: DiffPanel, forward: bool) -> void:
	var index: int = entry_of_file(file_of(panel))
	var step: int = 1 if forward else -1
	var next: int = index + step
	while next >= 0 and next < _entries.size():
		if _has_lines(next):
			_reveal_card_row(next, 0 if forward else -1)
			return
		next += step


# --- Entries and heights ----------------------------------------------------


func _reset() -> void:
	_entries.clear()
	_entry_of.clear()
	_file_of_path.clear()
	_measured.clear()
	_bar_room.clear()
	selected_file = -1
	_tops = PackedFloat64Array([0.0])
	_offset = 0.0
	_wanted_entry = -1
	_generation = -1
	_window = Vector2i(-1, -1)
	_top_entry = -1
	_pending = {}
	_change_stop = {}
	set_find_current(-1, Vector4i(-1, 0, 0, 0))
	for index: int in _shown.keys():
		_release(index)
	_layout()


func _on_stream_changed(changed_host: String, file: int) -> void:
	if changed_host != host:
		return
	if session == null or not is_node_ready():
		return
	if file < 0:
		_read_entries()
		return
	var index: int = int(_entry_of.get(file, -1))
	if index < 0:
		return
	var rows: Array = session.stream_entries(host, index, 1)
	if rows.is_empty() or int((rows[0] as Dictionary).get("file", -1)) != file:
		_read_entries()
		return
	_entries[index] = rows[0]
	_remeasure([index])
	var panel: DiffPanel = panel_of_entry(index)
	if panel != null:
		_fill(panel, index)
	_strip.invalidate()
	if not _pending.is_empty() and int(_pending["file"]) == file:
		_pending["changed"] = true
	_run_pending()


## Reads every entry; a new generation (another commit, the mode switched)
## starts at the top with fresh panels.
func _read_entries() -> void:
	var generation: int = session.stream_generation(host)
	var anchor: Vector2 = _anchor()
	var fresh: bool = generation != _generation
	if fresh:
		for index: int in _shown.keys():
			_release(index)
		_measured.clear()
		_bar_room.clear()
		_generation = generation
		_window = Vector2i(-1, -1)
		# Another commit or the mode switched: a waiting step and the Find
		# bar end.
		_pending = {}
		_change_stop = {}
		_find.close()
		set_find_current(-1, Vector4i(-1, 0, 0, 0))
	var count: int = session.stream_entry_count(host)
	var read: Array = session.stream_entries(host, 0, count)
	_entries.clear()
	_entry_of.clear()
	_file_of_path.clear()
	for data: Dictionary in read:
		if String(data.get("kind", "")) == "file":
			_entry_of[int(data["file"])] = _entries.size()
			_file_of_path[String(data["path"])] = int(data["file"])
		_entries.append(data)
	# Panels keep their file when it is still a card (a group opened above it).
	var keep: Dictionary[int, DiffPanel] = {}
	for index: int in _shown.keys():
		var panel: DiffPanel = _shown[index]
		var moved: int = int(_entry_of.get(file_of(panel), -1))
		if moved >= 0 and not keep.has(moved):
			keep[moved] = panel
		else:
			_free_panel(panel)
	_shown = keep
	_recompute_tops()
	if fresh:
		_offset = 0.0
		_wanted_entry = -1
		_top_entry = -1
	else:
		_restore_anchor(anchor)
	for index: int in _shown:
		_fill(_shown[index], index)
	if fresh:
		# Before the first layout, so the list's selection scrolls the new
		# stream instead of the stream's top selecting its first file.
		entries_read.emit(true)
	_layout()
	if not fresh:
		entries_read.emit(false)
	_run_pending()


## The file (or group row) at the top of the view and how far into it.
func _anchor() -> Vector2:
	var index: int = entry_at_offset(_offset)
	if index < 0:
		return Vector2(-1, 0)
	var data: Dictionary = _entries[index]
	var key: int = int(data["file"]) if String(data.get("kind", "")) == "file" else -2 - index
	return Vector2(key, _offset - _tops[index])


func _restore_anchor(anchor: Vector2) -> void:
	if _wanted_entry >= 0 and _wanted_entry < _entries.size():
		_offset = clampf(_tops[_wanted_entry], 0.0, max_scroll_offset())
		if _tops[_wanted_entry] <= max_scroll_offset() + 0.5:
			_wanted_entry = -1
		return
	_wanted_entry = -1
	var key: int = int(anchor.x)
	var index: int = int(_entry_of.get(key, -1)) if key >= 0 else (-2 - key if key <= -2 else -1)
	if index < 0 or index >= _entries.size():
		_offset = clampf(_offset, 0.0, max_scroll_offset())
		return
	_offset = clampf(_tops[index] + minf(anchor.y, maxf(0.0, entry_height(index) - 1.0)), 0.0, max_scroll_offset())


func _recompute_tops() -> void:
	_tops.resize(_entries.size() + 1)
	var y: float = 0.0
	for i: int in _entries.size():
		_tops[i] = y
		y += _entry_height(i)
	_tops[_entries.size()] = y
	_strip.invalidate()


## Measures entries `indices` again, keeping the top of the view in place.
func _remeasure(indices: Array[int]) -> void:
	var anchor: Vector2 = _anchor()
	var changed: bool = false
	for index: int in indices:
		if index >= 0 and index < _entries.size() and not is_equal_approx(_entry_height(index), entry_height(index)):
			changed = true
	if not changed:
		return
	_recompute_tops()
	_restore_anchor(anchor)
	_layout()


func _remeasure_all() -> void:
	if _entries.is_empty():
		_layout()
		return
	var anchor: Vector2 = _anchor()
	_recompute_tops()
	_restore_anchor(anchor)
	_layout()


func diff_mode_changed(_viewer: String) -> void:
	_remeasure_all()


## Entry `index`'s height: a group row, a collapsed card's header, or the
## header and its body.
func _entry_height(index: int) -> float:
	var data: Dictionary = _entries[index]
	if String(data.get("kind", "")) != "file":
		return _group_height
	if bool(data.get("collapsed", false)):
		return _header_height
	return _header_height + _body_height(index)


func _body_height(index: int) -> float:
	var data: Dictionary = _entries[index]
	var file: int = int(data["file"])
	var state: String = String(data.get("state", "none"))
	var message: float = float(get_theme_constant(&"message_height", THEME_TYPE))
	if state != "ready":
		if state == "error":
			return message
		var guess: int = int(data.get("estimate_split" if Core.diff_mode("text") == "split" else "estimate", -1))
		return guess * _row_height + float(_bar_room.get(file, 0.0)) if guess > 0 else message
	var info: Dictionary = session.slot_diff_info(String(data["slot"]))
	match DiffPanel.body_kind(info):
		"lines":
			return _line_rows(info) * _row_height + float(_bar_room.get(file, 0.0))
		"image":
			return _image_height(info)
		"preview":
			if _measured.has(file):
				return _measured[file]
			return maxf(message, int(data.get("rows", 0)) * _row_height)
	return message


## Rows of a card's lines as its panel shows them (side by side or not).
static func _line_rows(info: Dictionary) -> int:
	var split: bool = DiffPanel.shown_mode(info) == "split"
	return int(info.get("split_count", info.get("line_count", 0))) if split else int(info.get("line_count", 0))


## The image at 100% with the viewer's bar, at least `image_min_height`, at
## most the view under the header.
func _image_height(info: Dictionary) -> float:
	var image: Dictionary = info.get("image", {})
	var tallest: float = 0.0
	for side: String in ["old", "new"]:
		tallest = maxf(tallest, float((image.get(side, {}) as Dictionary).get("height", -1)))
	var most: float = maxf(size.y - _header_height, 0.0)
	var least: float = float(get_theme_constant(&"image_min_height", THEME_TYPE))
	if tallest <= 0.0:
		return maxf(least, most)
	_image_meter.mode = DiffPanel.shown_mode(info)
	return clampf(_image_meter.height_for(tallest), least, maxf(least, most))


# --- Layout -----------------------------------------------------------------


func _queue_layout() -> void:
	if not _layout_queued:
		_layout_queued = true
		_layout.call_deferred()


## Places a panel over each card on screen, drives their bodies, draws the
## group rows and asks for the rows around the view.
func _layout() -> void:
	_layout_queued = false
	if not is_node_ready():
		return
	_laying_out = true
	var height: float = size.y
	_offset = clampf(_offset, 0.0, max_scroll_offset())
	_strip.visible = not _entries.is_empty()
	var strip_width: float = _strip.column_width() if _strip.visible else 0.0
	_strip.offset_left = -strip_width
	_strip.queue_redraw()
	var width: float = size.x - strip_width
	var wanted: Dictionary[int, bool] = {}
	var first: int = entry_at_offset(_offset)
	var last: int = first
	if first >= 0:
		var index: int = first
		while index < _entries.size() and _tops[index] < _offset + height:
			last = index
			if String(_entries[index].get("kind", "")) == "file":
				wanted[index] = true
			index += 1
	for index: int in _shown.keys():
		if not wanted.has(index):
			_release(index)
	for index: int in wanted:
		var panel: DiffPanel = _shown.get(index, null)
		if panel == null:
			panel = _take_panel()
			_shown[index] = panel
			_fill(panel, index)
		_place(panel, index, width, height)
	_trim_pool()
	_laying_out = false
	_find.place()
	queue_redraw()
	if first >= 0:
		_ask_window(first, last)
	var top: int = top_entry()
	if top != _top_entry:
		_top_entry = top
		top_changed.emit(top)


func _place(panel: DiffPanel, index: int, width: float, height: float) -> void:
	var card_top: float = _tops[index] - _offset
	var card_bottom: float = _tops[index + 1] - _offset
	var collapsed: bool = bool(_entries[index].get("collapsed", false))
	var y: float = card_top
	if card_top < 0.0 and not collapsed:
		# The header stays at the top until the card's end pushes it up.
		y = minf(0.0, card_bottom - _header_height)
	var bottom: float = minf(card_bottom, height)
	panel.position = Vector2(0.0, y)
	panel.set_card_top_line(y > 0.0)
	# Pushed up to its card's end, the header's own bottom line would sit on
	# the next header's top line.
	panel.set_card_pushed(card_bottom - y <= _header_height)
	panel.size = Vector2(width, maxf(_header_height, bottom - y))
	panel.show()
	# Sized now, so the lines' view has its page before it is driven.
	panel.notification(Container.NOTIFICATION_SORT_CHILDREN)
	var full: float = card_bottom - card_top - _header_height
	var inner: float = maxf(0.0, y - card_top)
	panel.set_card_slice(inner, maxf(full, 0.0))
	panel.view().drive_scroll_offset(inner)


## Shows entry `index`'s file in `panel`: its info, its collapsed state, and
## a clean panel when it showed another file.
func _fill(panel: DiffPanel, index: int) -> void:
	var data: Dictionary = _entries[index]
	var file: int = int(data["file"])
	var card: Dictionary = _card_of.get(panel, {})
	if int(card.get("file", -1)) != file or int(card.get("generation", -1)) != _generation:
		panel.clear()
	_card_of[panel] = {"file": file, "slot": String(data["slot"]), "generation": _generation}
	panel.show_collapsed(bool(data.get("collapsed", false)))
	panel.view().find_current = _find_current if file == _find_file else Vector4i(-1, 0, 0, 0)
	var info: Dictionary = session.slot_diff_info(String(data["slot"]))
	if String(info.get("state", "none")) == "none":
		# Not read yet (collapsed, or just come into the window): the header
		# from the entry, the body loading.
		info = {"state": "loading", "kind": "commit", "path": data.get("path", ""),
			"original_path": data.get("original_path", ""), "code": data.get("code", ""),
			"additions": data.get("additions", 0), "deletions": data.get("deletions", 0),
			"message": data.get("message", false)}
	panel.show_info(info)


func _ask_window(first: int, last: int) -> void:
	# A screen above and below loads ahead.
	var ahead: int = maxi(4, last - first + 1)
	var from: int = maxi(0, first - ahead)
	var to: int = mini(_entries.size() - 1, last + ahead)
	if Vector2i(from, to) != _window:
		_window = Vector2i(from, to)
		session.set_stream_window(host, from, to - from + 1)


func _draw_rows() -> void:
	var background: Color = get_theme_color(&"background", DiffView.DIFF_THEME_TYPE)
	draw_rect(Rect2(Vector2.ZERO, size), background)
	var first: int = entry_at_offset(_offset)
	if first < 0:
		return
	var width: float = size.x - (_strip.column_width() if _strip.visible else 0.0)
	var index: int = first
	while index < _entries.size() and _tops[index] < _offset + size.y:
		var data: Dictionary = _entries[index]
		if String(data.get("kind", "")) != "file":
			var rect: Rect2 = Rect2(0.0, _tops[index] - _offset, width, _group_height)
			draw_rect(rect, get_theme_color(&"group_bg", THEME_TYPE))
			_painter.draw(self, rect, data)
			# The line between files on its top edge, as a card header has.
			if draws_group_line(index):
				draw_rect(Rect2(rect.position, Vector2(width, 1.0)), get_theme_color(&"separator_color", THEME_TYPE))
		index += 1


## Whether group row `index` draws the line between files on its top edge
## (not at the stream's own top edge).
func draws_group_line(index: int) -> bool:
	return _tops[index] - _offset > 0.0


# --- Panels -----------------------------------------------------------------


func _take_panel() -> DiffPanel:
	var panel: DiffPanel = null
	if not _free.is_empty():
		panel = _free.pop_back()
	else:
		var started: int = Time.get_ticks_usec()
		panel = PANEL.instantiate() as DiffPanel
		panel.set_anchors_preset(Control.PRESET_TOP_LEFT)
		# Placed by `_place`: a size under its minimum grows right and down,
		# never shifting the card sideways.
		panel.grow_horizontal = Control.GROW_DIRECTION_END
		panel.grow_vertical = Control.GROW_DIRECTION_END
		add_child(panel)
		panel.make_card()
		_bind(panel)
		_make_usec += Time.get_ticks_usec() - started
		_panel_count += 1
		if _header_height <= 0.0:
			_header_height = panel.header_height()
	_peak_panels = maxi(_peak_panels, _shown.size() + _free.size() + 1)
	return panel


func _release(index: int) -> void:
	var panel: DiffPanel = _shown.get(index, null)
	_shown.erase(index)
	if panel != null:
		_free_panel(panel)


func _free_panel(panel: DiffPanel) -> void:
	panel.hide()
	var focus: Control = get_viewport().gui_get_focus_owner() if is_inside_tree() else null
	if focus != null and panel.is_ancestor_of(focus):
		panel.view().release_focus()
	_free.append(panel)


## Keeps SPARE_PANELS hidden panels; the others go.
func _trim_pool() -> void:
	while _free.size() > SPARE_PANELS:
		var panel: DiffPanel = _free.pop_front()
		_card_of.erase(panel)
		panel.queue_free()


## Whether `panel`'s card is still of the stream shown (a stale one asks
## nothing of core).
func _live(panel: DiffPanel) -> bool:
	var card: Dictionary = _card_of.get(panel, {})
	return session != null and not card.is_empty() and int(card["generation"]) == session.stream_generation(host)


## Connects a new panel once: every source and request reads the slot its
## card shows now, so a reused panel never reaches the file it showed before.
func _bind(panel: DiffPanel) -> void:
	panel.set_source(func(start: int, count: int) -> Array:
		return session.slot_diff_lines(slot_of(panel), start, count) if _live(panel) else [])
	panel.set_split_source(func(start: int, count: int) -> Array:
		return session.diff_split_rows(slot_of(panel), start, count) if _live(panel) else [])
	panel.set_image_source(func(side: String) -> Dictionary:
		return session.image_side(slot_of(panel), side) if _live(panel) else {})
	panel.set_markdown_source(func(start: int, count: int) -> Array:
		return session.markdown_blocks(slot_of(panel), start, count) if _live(panel) else [],
		func(index: int) -> Dictionary:
			return session.markdown_image(slot_of(panel), index) if _live(panel) else {},
		func(gap: int, how: String) -> void:
			if _live(panel):
				session.expand_markdown(slot_of(panel), gap, how))
	panel.set_change_source(func(split: bool, from_row: int, forward: bool) -> int:
		return session.diff_change_row(slot_of(panel), split, from_row, forward) if _live(panel) else -1)
	panel.set_moved_source(func(split: bool, row: int, side: int) -> Dictionary:
		return session.diff_moved_target(slot_of(panel), split, row, side) if _live(panel) else {})
	panel.load_full_requested.connect(func() -> void:
		if _live(panel):
			session.stream_load_full(host, int(_card_of[panel]["generation"]), file_of(panel)))
	panel.expand_requested.connect(func(gap: int, how: String) -> void:
		if _live(panel):
			session.expand_diff(slot_of(panel), gap, how))
	panel.whole_file_requested.connect(func(whole: bool) -> void:
		if _live(panel):
			session.show_whole_diff(slot_of(panel), whole))
	panel.whitespace_shown_requested.connect(func() -> void:
		if _live(panel):
			session.show_whitespace(slot_of(panel)))
	panel.open_side_requested.connect(func(side: String) -> void:
		if _live(panel):
			session.open_version(slot_of(panel), side))
	panel.file_link_requested.connect(func(path: String) -> void: file_link_requested.emit(path))
	panel.collapse_toggled.connect(func() -> void:
		if _live(panel):
			var index: int = entry_of_file(file_of(panel))
			session.set_stream_collapsed(host, _generation, file_of(panel), not bool(entry(index).get("collapsed", false))))
	panel.card_bar_toggled.connect(func() -> void:
		var file: int = file_of(panel)
		if _live(panel) and file >= 0 and not is_equal_approx(float(_bar_room.get(file, 0.0)), panel.card_bar_room()):
			_bar_room[file] = panel.card_bar_room()
			_remeasure([entry_of_file(file)]))
	panel.header_menu_requested.connect(func(at: Vector2) -> void:
		header_menu_requested.emit(file_of(panel), path_of(panel), at))
	panel.header_panel().gui_input.connect(_on_header_wheel.bind(panel))
	var view: DiffView = panel.view()
	view.reveal_host = func(top: float, bottom: float) -> void:
		var index: int = entry_of_file(file_of(panel))
		if index >= 0:
			var body: float = _tops[index] + _header_height
			_reveal(body + top, body + bottom)
	view.scroll_by_host = func(dy: float) -> void: set_scroll_offset(_offset + dy)
	view.edge_crossed.connect(func(forward: bool) -> void: _cross(panel, forward))
	view.context_menu_requested.connect(func(_row: int, at: Vector2) -> void:
		diff_menu_requested.emit(panel, view.get_screen_position() + at))
	view.gui_input.connect(func(event: InputEvent) -> void:
		if event.is_action_pressed("ui_left", false, true) and view.h_scroll() <= 0.0:
			left_requested.emit()
			view.accept_event())
	panel.image_view().wheel_host = func(notches: float) -> void:
		set_scroll_offset(_offset + notches * VirtualList.WHEEL_ROWS * _row_height)
	panel.markdown_view().wheel_host = func(dy: float) -> void: set_scroll_offset(_offset + dy)
	panel.markdown_view().content_resized.connect(func() -> void:
		var file: int = file_of(panel)
		var shown: float = panel.markdown_view().content_height()
		if file >= 0 and panel.showing_preview() and shown > 0.0 and not is_equal_approx(float(_measured.get(file, -1.0)), shown):
			_measured[file] = shown
			_remeasure([entry_of_file(file)]))


func _on_header_wheel(event: InputEvent, _panel: DiffPanel) -> void:
	if ThemeManager.code_wheel(self, event):
		accept_event()
		return
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse != null and mouse.pressed and mouse.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
		var direction: float = -1.0 if mouse.button_index == MOUSE_BUTTON_WHEEL_UP else 1.0
		var factor: float = mouse.factor if mouse.factor > 0.0 else 1.0
		set_scroll_offset(_offset + direction * factor * VirtualList.WHEEL_ROWS * _row_height)
		accept_event()


# --- Find and F7 across files ----------------------------------------------


func _on_find_changed(changed_host: String) -> void:
	if changed_host != host:
		return
	_strip.invalidate()
	_find.count_changed()


## The Find bar's current match, `(row, side, start, end)` in file `file`'s
## card (-1: none), tinted in its card.
func set_find_current(file: int, current: Vector4i) -> void:
	_find_file = file
	_find_current = current
	for index: int in _shown:
		var panel: DiffPanel = _shown[index]
		panel.view().find_current = current if file_of(panel) == file else Vector4i(-1, 0, 0, 0)


## The cards' rows are read again (what they find changed).
func reload_found() -> void:
	for panel: DiffPanel in _shown.values():
		panel.view().invalidate()
	_strip.invalidate()


## Whether file `file`'s card is open in the stream with its diff read (or
## failed).
func card_ready(file: int) -> bool:
	var data: Dictionary = entry(entry_of_file(file))
	if data.is_empty() or bool(data.get("collapsed", false)):
		return false
	var state: String = String(data.get("state", "none"))
	return state == "ready" or state == "error"


## Runs `action` once file `file`'s card is open with its diff read: at once
## when it is, else after revealing it (its Folded files group and the card
## opened, `RepoSession.stream_reveal`) and scrolling to it, so it loads.
## With `change`, it waits for the card's next change as well (a gap
## opening). One step waits at a time; a new one replaces it.
func when_card_ready(file: int, action: Callable, change: bool = false) -> void:
	_pending = {}
	if session == null:
		return
	if card_ready(file) and not change:
		action.call()
		return
	_pending = {"generation": _generation, "file": file, "action": action, "change": change, "changed": false}
	var index: int = entry_of_file(file)
	if index < 0 or bool(entry(index).get("collapsed", false)):
		session.stream_reveal(host, _generation, file)
	if index >= 0 and not change:
		_bring_into_view(index)


## The last F7 stop: `{file, row, block, offset}` (empty for none).
func last_change_stop() -> Dictionary:
	return _change_stop


## Drops the step waiting for a card.
func cancel_pending() -> void:
	_pending = {}


func has_pending() -> bool:
	return not _pending.is_empty()


func _run_pending() -> void:
	if _pending.is_empty() or session == null:
		return
	if int(_pending["generation"]) != _generation or session.stream_generation(host) != _generation:
		_pending = {}
		return
	var file: int = int(_pending["file"])
	var index: int = entry_of_file(file)
	if index < 0:
		return
	if not card_ready(file):
		_bring_into_view(index)
		return
	if bool(_pending["change"]) and not bool(_pending["changed"]):
		return
	var action: Callable = _pending["action"]
	_pending = {}
	action.call()


## Scrolls entry `index`'s top to the top of the view unless it is on screen
## (so it comes into the window and loads).
func _bring_into_view(index: int) -> void:
	var y: float = entry_y(index)
	if y < 0.0 or y > size.y - _header_height:
		scroll_to_entry(index)


## The slot of file `file`'s card, or "".
func slot_of_file(file: int) -> String:
	return String(entry(entry_of_file(file)).get("slot", ""))


## Whether file `file`'s card shows a Markdown preview.
func is_preview(file: int) -> bool:
	var slot: String = slot_of_file(file)
	return not slot.is_empty() and session != null and DiffPanel.body_kind(session.slot_diff_info(slot)) == "preview"


## Where row `row` of file `file`'s lines starts, from the stream's top.
func card_row_y(file: int, row: int) -> float:
	return entry_top(entry_of_file(file)) + _header_height + row * _row_height


## Scrolls so row `row` of file `file`'s lines shows under the sticky
## header and below `covered` pixels of it: in the middle of the view when
## it is not on screen.
func reveal_card_row(file: int, row: int, covered: float = 0.0) -> void:
	var top: float = card_row_y(file, row)
	if top < _offset + _header_height + covered or top + _row_height > _offset + size.y:
		center_card_row(file, row)


## Scrolls row `row` of file `file`'s lines to the middle of the view under
## the sticky header.
func center_card_row(file: int, row: int) -> void:
	var top: float = card_row_y(file, row)
	set_scroll_offset(top - _header_height - (size.y - _header_height - _row_height) / 2.0)


## The row of file `file`'s lines at the top of the view (under the sticky
## header), -1 when its lines start below it.
func row_at_top(file: int) -> int:
	var body: float = entry_top(entry_of_file(file)) + _header_height
	var inside: float = _offset + _header_height - body
	return int(inside / _row_height) if inside >= 0.0 else -1


## Next (`forward`) or previous change across files, wrapping: the next
## change block of the card F7 is in, else the next file's first (its top
## when it has none; a Markdown preview's changed blocks).
func step_change(forward: bool) -> void:
	if session == null or _entries.is_empty():
		return
	var origin: Vector2i = _change_origin(forward)
	if origin.x < 0:
		return
	var file: int = origin.x
	if is_preview(file) and _preview_step(file, forward, origin.y):
		return
	_ask_change(file, origin.y, forward)


## The file and row F7 steps from: the last stop when the view hasn't moved
## since (as one file's F7 counts from its last block), else the focused
## card's caret, else the card at the top of the view (the row there, or -1
## for its top).
func _change_origin(forward: bool) -> Vector2i:
	if not _change_stop.is_empty() and is_equal_approx(float(_change_stop["offset"]), _offset) \
			and entry_of_file(int(_change_stop["file"])) >= 0:
		return Vector2i(int(_change_stop["file"]), int(_change_stop["row"]))
	var focus: Control = get_viewport().gui_get_focus_owner() if is_inside_tree() else null
	for panel: DiffPanel in _shown.values():
		if focus != null and panel.view() == focus and _has_lines(entry_of_file(file_of(panel))):
			return Vector2i(file_of(panel), panel.view().selection_caret().x)
	var index: int = top_entry()
	while index >= 0 and index < _entries.size() and String(_entries[index].get("kind", "")) != "file":
		index += 1 if forward else -1
	if index < 0 or index >= _entries.size():
		index = 0
		while index < _entries.size() and String(_entries[index].get("kind", "")) != "file":
			index += 1
		if index >= _entries.size():
			return Vector2i(-1, -1)
	var file: int = int(_entries[index]["file"])
	var row: int = row_at_top(file) if _has_lines(index) else -1
	# A block starting on the first row shown is still ahead going forward.
	return Vector2i(file, row - 1 if forward and row >= 0 else row)


func _ask_change(file: int, from_row: int, forward: bool) -> void:
	var split: bool = Core.diff_mode("text") == "split"
	var step: Dictionary = session.stream_change_step(host, _generation, file, from_row, split, forward)
	if step.is_empty():
		return
	var to: int = int(step["file"])
	var row: int = int(step["row"])
	if row == -2 or not card_ready(to):
		var generation_now: int = _generation
		when_card_ready(to, func() -> void:
			if _generation == generation_now:
				_ask_change(to, -2, forward))
		return
	_arrive_change(to, row, forward)


func _arrive_change(file: int, row: int, forward: bool) -> void:
	var index: int = entry_of_file(file)
	if is_preview(file):
		scroll_to_entry(index)
		_change_stop = {"file": file, "row": -1, "block": -1, "offset": _offset}
		_preview_arrive.call_deferred(file, forward, _generation)
		return
	if row >= 0 and _has_lines(index):
		center_card_row(file, row)
	else:
		scroll_to_entry(index)
	_change_stop = {"file": file, "row": row, "block": -1, "offset": _offset}


## Arrived at a Markdown preview card: its first (last) changed block, once
## the preview is laid out; none, its top stays.
func _preview_arrive(file: int, forward: bool, generation_then: int) -> void:
	await get_tree().process_frame
	if generation_then != _generation or entry_of_file(file) < 0:
		return
	var stops: PackedFloat64Array = _preview_stops(file)
	if stops.is_empty():
		return
	_go_to_block(file, 0 if forward else stops.size() - 1, stops)


## F7 inside a Markdown preview card: its next (previous) changed block;
## false past its last (first), for the next file.
func _preview_step(file: int, forward: bool, _row: int) -> bool:
	var stops: PackedFloat64Array = _preview_stops(file)
	if stops.is_empty():
		return false
	var at: int = -1
	if int(_change_stop.get("file", -1)) == file and is_equal_approx(float(_change_stop.get("offset", -1.0)), _offset):
		at = int(_change_stop.get("block", -1))
		at = at + 1 if forward else (at - 1 if at >= 0 else stops.size() - 1)
	else:
		var inside: float = _offset - entry_top(entry_of_file(file))
		at = -1
		if forward:
			for i: int in stops.size():
				if stops[i] > inside + 1.0:
					at = i
					break
			at = stops.size() if at < 0 else at
		else:
			for i: int in range(stops.size() - 1, -1, -1):
				if stops[i] < inside - 1.0:
					at = i
					break
	if at < 0 or at >= stops.size():
		# Past its blocks: on to the next (previous) file.
		_ask_change(file, 1 << 30 if forward else 0, forward)
		return true
	_go_to_block(file, at, stops)
	return true


func _go_to_block(file: int, block: int, stops: PackedFloat64Array) -> void:
	set_scroll_offset(entry_top(entry_of_file(file)) + stops[block])
	_change_stop = {"file": file, "row": -1, "block": block, "offset": _offset}


## Where each changed block of file `file`'s preview is, from the card's
## top (its header's top, so the block shows under the sticky header).
func _preview_stops(file: int) -> PackedFloat64Array:
	var panel: DiffPanel = panel_of_file(file)
	if panel == null or not panel.showing_preview():
		return PackedFloat64Array()
	return panel.markdown_view().change_stops()


# --- Input ------------------------------------------------------------------


func _gui_input(event: InputEvent) -> void:
	if ThemeManager.code_wheel(self, event):
		accept_event()
		return
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse == null or not mouse.pressed:
		return
	if mouse.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
		_on_header_wheel(event, null)
		return
	if mouse.button_index == MOUSE_BUTTON_LEFT:
		var index: int = entry_at_offset(_offset + mouse.position.y)
		var data: Dictionary = entry(index)
		if String(data.get("kind", "")) == "group" and mouse.position.y < entry_y(index) + _group_height:
			group_toggle_requested.emit(String(data["name"]), not bool(data.get("open", false)))
			accept_event()


## Clicks group row `index` (for tests).
func click_group(index: int) -> void:
	var data: Dictionary = entry(index)
	if String(data.get("kind", "")) == "group":
		group_toggle_requested.emit(String(data["name"]), not bool(data.get("open", false)))


func _apply_theme() -> void:
	_painter.update_theme(self)
	_row_height = float(maxi(1, get_theme_constant(&"row_height", DiffView.DIFF_THEME_TYPE)))
	_group_height = float(maxi(1, get_theme_constant(&"row_height", VirtualList.THEME_TYPE)))
	var probe: DiffPanel = null
	if not _free.is_empty():
		probe = _free[0]
	elif not _shown.is_empty():
		probe = _shown.values()[0]
	elif is_inside_tree():
		# A panel to measure the header with; the first card reuses it.
		probe = _take_panel()
		_free_panel(probe)
	if probe != null:
		_header_height = probe.header_height()
