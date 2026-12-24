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
## The file name or a folder (`src/app/`) of a card's path was clicked; `rect`
## is where `label` draws it.
signal path_clicked(panel: DiffPanel, path: String, label: Control, rect: Rect2)
## A folder of a card's path was right-clicked at `at` (screen).
signal folder_menu_requested(panel: DiffPanel, folder: String, at: Vector2)
## A card's lines were right-clicked at `at` (screen).
signal diff_menu_requested(panel: DiffPanel, at: Vector2)
## Left at the first column of a card's lines: back to the file list.
signal left_requested()
## A Markdown preview's link to another file of the repository.
signal file_link_requested(path: String)
## With `pickable_cards`: a card's check box was clicked (its file), or a
## group row's (its files).
signal pick_toggled(paths: PackedStringArray, include: bool)
signal group_pick_toggled(group: String, include: bool)
## With `pickable_cards`: a card's line or hunk boxes were clicked.
signal lines_picked(slot: String, lines: PackedInt32Array, include: bool)
## With `pickable_cards`: Space or a double-click on a card's lines.
signal lines_activated(panel: DiffPanel)
## A button of a card's message (such as Restore line endings, or a
## conflict card's choice).
signal card_action(panel: DiffPanel, id: String)
## A conflicted card's resolver (the `changes` host): a block header's
## button (`ours`, `theirs`, `both`).
signal block_action(panel: DiffPanel, block: int, action: String)
## A conflicted card's Show base.
signal base_requested(panel: DiffPanel, shown: bool)
## A conflicted card's previous / next block buttons.
signal conflict_step_requested(panel: DiffPanel, forward: bool)
## A conflict card without blocks asked to show its changed side (or back).
signal conflict_changes_requested(panel: DiffPanel, on: bool)
## The Undo on a card's "Used ours" strip.
signal undo_choice_requested(panel: DiffPanel)
## A card's panel showed its file's info again (filled, or its file changed).
signal card_shown(panel: DiffPanel)
## With `typeable_cards`: a button of the changed-on-disk strip of the card
## typed in (`reload` or `overwrite`).
signal disk_action(panel: DiffPanel, id: String)

const THEME_TYPE: StringName = &"DiffStream"
const PANEL: PackedScene = preload("res://ui/diff_view/diff_panel.tscn")
## Panels kept beyond those on screen.
const SPARE_PANELS: int = 1

var session: RepoSession = null:
	set = set_session
## Whose list the cards are (`RepoSession.set_stream`): `commit` (History),
## `compare`, `shelf` or `changes`. Set before the session.
var host: String = "commit"
## Whether the cards take ticks as Changes' list does (the `changes` host):
## a check box on each card's header and group row (from the entries'
## `pick`), line boxes on a card whose diff offers them (`pickable`). A
## card whose file cannot take line ticks (a rename, an image) shows
## neither. A conflicted file's card is its resolver.
var pickable_cards: bool = false:
	set(value):
		pickable_cards = value
		_painter.show_picks = value
## With commit groups, the cards' and group rows' boxes are number buttons
## with this label (`PickPainter.draw_group`); "" draws check boxes.
var group_label: String = "":
	set(value):
		if value == group_label:
			return
		group_label = value
		_painter.group_label = value
		for index: int in _shown:
			_shown[index].view().group_label = value
			if _shown[index].card_check() != null:
				_shown[index].card_check().group_label = value
		queue_redraw()
## Whether the cards take typing as Changes' One file diff does (the
## `changes` host): each card's panel has a `DiffEditing` on its slot, the
## session's one draft edits one card at a time, and the card it edits
## shows the unsaved dot on its header and the changed-on-disk strip under
## it. Putting the caret in another card (a click, Up or Down across the
## cards, a Find or F7 step into it) while the draft has unsaved edits asks
## first (`ask_leave`). Set before the session.
var typeable_cards: bool = false
## With `typeable_cards`: asks about the draft's unsaved edits, called with
## `(proceed, cancelled)` (`UnsavedEdits.leave`). Cancel puts the caret back
## in the card typed in.
var ask_leave: Callable = Callable()
## Completes a card's info before its panel shows it, called with
## `(panel, info)` and returning the info (a resolver's side names).
var info_hook: Callable = Callable()
## The file selected in the file list (-1: none): the card the diff actions
## act on while no card holds the focus, when it is on screen (the last
## cards never reach the top).
var selected_file: int = -1

## Numbers per entry in `_shape` (`RepoSession.stream_shape`).
const SHAPE: int = 9
const SHAPE_FILE: int = 0
const SHAPE_FLAGS: int = 1
const SHAPE_STATE: int = 2
const SHAPE_ROWS: int = 3
const SHAPE_SPLIT_ROWS: int = 4
const SHAPE_ESTIMATE: int = 5
const SHAPE_ESTIMATE_SPLIT: int = 6
const SHAPE_ADDED: int = 7
const SHAPE_REMOVED: int = 8
const FLAG_COLLAPSED: int = 1
const FLAG_CONFLICTED: int = 2
const STATES: PackedStringArray = ["none", "loading", "ready", "error"]

## Every entry as numbers (`stream_shape`), what heights, anchors, the
## strip and Find need, so thousands of cards lay out without a row each.
var _shape: PackedInt64Array = PackedInt64Array()
var _count: int = 0
## Entries read whole (`stream_entries`), by entry index: the cards on
## screen, group rows and what `entry` was asked for. Cleared when the
## entries or the ticks change.
var _cache: Dictionary[int, Dictionary] = {}
## Every file's path by file index (`stream_paths`).
var _paths: PackedStringArray = PackedStringArray()
## Each entry's top from the stream's top (one more: the total height).
var _tops: PackedFloat64Array = PackedFloat64Array([0.0])
## Entry index by file index, file index by path.
var _entry_of: Dictionary[int, int] = {}
var _file_of_path: Dictionary[String, int] = {}
## Measured body heights of image and preview cards, by file.
var _measured: Dictionary[int, float] = {}
## Each loaded card's last body height, by file: a card loading again
## (Changes' file edited, HEAD moved) keeps it while its panel keeps the
## old lines.
var _ready_height: Dictionary[int, float] = {}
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
## The last F8 stop: `{file, row, offset}`.
var _conflict_stop: Dictionary = {}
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
## The file of the first card after `_anchor`'s entry (-1: none): the
## anchor when that entry's card goes (its file committed, discarded).
var _anchor_next: int = -1
## Read once per layout pass of every height, not per entry.
var _split_mode: bool = false
var _message_height: float = 0.0
## The file whose card shows the changed-on-disk strip under its header
## (-1: none), and the strip's height.
var _disk_file: int = -1
var _disk_room: float = 0.0
## The height of the bar over a conflict's changed side.
var _side_bar_room: float = 0.0
## A binary image conflict card's previews, above its text.
var _preview_room: float = 0.0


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
	for panel: DiffPanel in _shown.values() + _free:
		if panel.view().editor != null:
			panel.view().editor.session = value
	_reset()
	if session != null:
		session.stream_changed.connect(_on_stream_changed)
		session.stream_find_changed.connect(_on_find_changed)


## Reads every entry again (the mode just switched on).
func reload() -> void:
	_on_stream_changed(host, -1)


# --- Queries ----------------------------------------------------------------


func entry_count() -> int:
	return _count


## Entry `index` whole (`stream_entries`), or {}.
func entry(index: int) -> Dictionary:
	return _current(index) if index >= 0 and index < _count else {}


## Whether entry `index` is a file's card (not a group row).
func is_file_entry(index: int) -> bool:
	return index >= 0 and index < _count and _shape[index * SHAPE + SHAPE_FILE] >= 0


## The file of entry `index`, or -1 (a group row).
func entry_file(index: int) -> int:
	return int(_shape[index * SHAPE + SHAPE_FILE]) if is_file_entry(index) else -1


func entry_collapsed(index: int) -> bool:
	return is_file_entry(index) and (_shape[index * SHAPE + SHAPE_FLAGS] & FLAG_COLLAPSED) != 0


## `none`, `loading`, `ready` or `error` (a group row: `none`).
func entry_state(index: int) -> String:
	return STATES[int(_shape[index * SHAPE + SHAPE_STATE])] if is_file_entry(index) else "none"


## Lines added and removed in entry `index`'s file, `(-1, -1)` when not known.
func entry_stat(index: int) -> Vector2i:
	if not is_file_entry(index):
		return Vector2i(-1, -1)
	return Vector2i(int(_shape[index * SHAPE + SHAPE_ADDED]), int(_shape[index * SHAPE + SHAPE_REMOVED]))


## The file index of `path` in the stream, or -1 (no card: gone, or in a
## closed group).
func file_of_path(path: String) -> int:
	var file: int = _file_of_path.get(path, -1)
	return file if _entry_of.has(file) else -1


## The entry of group `group`'s row, or -1.
func group_entry(group: String) -> int:
	for index: int in _count:
		if not is_file_entry(index) and String(_current(index).get("name", "")) == group:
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


## Every entry as numbers, `SHAPE` per entry (the strip reads them).
func shape() -> PackedInt64Array:
	return _shape


## Every entry's height as laid out (for the strip's overviews).
func entry_heights() -> PackedFloat64Array:
	var out: PackedFloat64Array = PackedFloat64Array()
	out.resize(_count)
	for i: int in _count:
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


## `AutoScroll` scrolls the stream from anywhere over it, not a card.
func is_scroll_host() -> bool:
	return true


## Axes the stream can scroll now (see `AutoScroll.scroll_axes`).
func scroll_axes() -> Vector2i:
	return Vector2i(0, 1 if max_scroll_offset() > 0.0 else 0)


## Scrolls by `delta` pixels.
func scroll_by(delta: Vector2) -> void:
	set_scroll_offset(_offset + delta.y)


## The entry at `y` pixels from the stream's top (the last past the end).
func entry_at_offset(y: float) -> int:
	if _count == 0:
		return -1
	var low: int = 0
	var high: int = _count - 1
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
	return path_of_file(file_of(panel))


## The path of file `file`, or "".
func path_of_file(file: int) -> String:
	return _paths[file] if file >= 0 and file < _paths.size() else ""


## The entry's top in the view (negative above it).
func entry_y(index: int) -> float:
	return entry_top(index) - _offset


# --- Moving -----------------------------------------------------------------


## Puts entry `index`'s top at the top of the view.
func scroll_to_entry(index: int) -> void:
	if index < 0 or index >= _count:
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
	if not is_file_entry(index) or entry_collapsed(index) or entry_state(index) != "ready":
		return false
	return DiffPanel.body_kind(session.slot_diff_info(_slot(entry_file(index)))) == "lines"


## The diff slot of file `file`'s card.
func _slot(file: int) -> String:
	return "%s#%d:%d" % [host, _generation, file]


## Scrolls row `row` (-1: the last) of entry `index`'s lines into view and
## puts the caret on it.
func _reveal_card_row(index: int, row: int) -> void:
	var info: Dictionary = session.slot_diff_info(_slot(entry_file(index)))
	var rows: int = _line_rows(info)
	if rows <= 0:
		return
	var at: int = rows - 1 if row < 0 else mini(row, rows - 1)
	var top: float = _tops[index] + _head(index) + at * _row_height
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
	while next >= 0 and next < _count:
		if _has_lines(next):
			_reveal_card_row(next, 0 if forward else -1)
			return
		next += step


# --- Typing in cards ---------------------------------------------------------


## The text caret went past the first or last line of `panel`'s file: on
## into the next card that can be typed in (skipping collapsed and
## read-only ones and conflict cards without text, waiting for one not loaded yet), on its first shown
## line going down (its last going up) at display column `column`.
func _cross_text(panel: DiffPanel, forward: bool, column: int) -> void:
	_cross_text_from(entry_of_file(file_of(panel)), forward, column)


func _cross_text_from(index: int, forward: bool, column: int) -> void:
	var step: int = 1 if forward else -1
	var next: int = index + step
	while next >= 0 and next < _count:
		if is_file_entry(next) and not entry_collapsed(next):
			var file: int = entry_file(next)
			# Not loaded yet, or loading again in place (its file changed):
			# waits for it rather than skipping it.
			var reloading: bool = card_ready(file) \
					and String(session.slot_diff_info(_slot(file)).get("state", "")) == "loading"
			if not card_ready(file) or reloading:
				var generation_now: int = _generation
				var from: int = next
				when_card_ready(file, func() -> void:
					if _generation == generation_now:
						_cross_text_from(from - step, forward, column), reloading)
				return
			if _has_lines(next) and session.draft_editable(_slot(file)):
				_enter_card(next, not forward, column)
				return
		next += step


## Puts the text caret in entry `index`'s card (its last shown line with
## `last`, else its first) at display column `column`, scrolled into view.
func _enter_card(index: int, last: bool, column: int) -> void:
	_reveal_card_row(index, -1 if last else 0)
	var panel: DiffPanel = panel_of_entry(index)
	if panel == null:
		# Scrolled to, not laid out yet.
		_layout()
		panel = panel_of_entry(index)
	if panel != null and panel.view().editor != null:
		panel.view().grab_focus()
		panel.view().editor.arrive(last, column)


## Back to the card the draft edits (Cancel when entering another one): the
## caret where it was, scrolled into view.
func focus_draft_card() -> void:
	if session == null:
		return
	var status: Dictionary = session.draft_status()
	var file: int = file_of_slot(String(status.get("slot", "")))
	var index: int = entry_of_file(file)
	if index < 0:
		return
	var panel: DiffPanel = panel_of_entry(index)
	if panel == null:
		scroll_to_entry(index)
		_layout()
		panel = panel_of_entry(index)
	if panel == null or panel.view().editor == null:
		return
	var editor: DiffEditing = panel.view().editor
	panel.view().grab_focus()
	if editor.is_active():
		editor.reveal()
	else:
		var caret: Vector2i = status.get("caret", Vector2i(-1, -1))
		editor.place(caret if caret.x >= 0 else Vector2i(0, 0))


## Asks about the draft's unsaved edits (another card wants the caret):
## Cancel runs `cancelled`, then puts the caret back in the card typed in.
func _ask_leave(proceed: Callable, cancelled: Callable) -> void:
	if not ask_leave.is_valid():
		if cancelled.is_valid():
			cancelled.call()
		return
	ask_leave.call(proceed, func() -> void:
		if cancelled.is_valid():
			cancelled.call()
		focus_draft_card())


## Runs `action`, a step into file `file`'s card (Find, F7): at once, or
## while another card has unsaved typing, after asking about it (nothing on
## Cancel).
func guard_card(file: int, action: Callable) -> void:
	if not typeable_cards or session == null or not ask_leave.is_valid():
		action.call()
		return
	var status: Dictionary = session.draft_status()
	if not bool(status.get("dirty", false)) or file_of_slot(String(status.get("slot", ""))) == file \
			or file < 0:
		action.call()
		return
	ask_leave.call(action, Callable())


## The file a card slot names (`changes#<generation>:<file>`), or -1 for
## another generation's or none.
func file_of_slot(slot: String) -> int:
	var prefix: String = "%s#%d:" % [host, _generation]
	return int(slot.substr(prefix.length())) if slot.begins_with(prefix) else -1


## Whether `panel`'s card has its file's text caret.
func typing_in(panel: DiffPanel) -> bool:
	return panel != null and panel.view().editor != null and panel.view().editor.is_active() \
			and panel.view().editor.editable()


## The unsaved dot on the header of the card the draft edits and the
## changed-on-disk strip under it; the strip changes the card's height.
func _show_draft(panel: DiffPanel, index: int, slot: String) -> void:
	if not typeable_cards:
		return
	var status: Dictionary = session.draft_status()
	var mine: bool = String(status.get("slot", "")) == slot
	var dirty: bool = mine and bool(status.get("dirty", false))
	panel.set_unsaved(dirty)
	var disk: bool = dirty and bool(status.get("conflict", false))
	panel.show_disk_changed(disk)
	var file: int = entry_file(index)
	var was: int = _disk_file
	if disk:
		_disk_file = file
	elif _disk_file == file:
		_disk_file = -1
	if was != _disk_file and not _laying_out:
		_remeasure([index, entry_of_file(was)])


## The height of entry `index`'s card header: with the changed-on-disk strip
## under it on the card typed in.
func _head(index: int) -> float:
	if _disk_file >= 0 and index >= 0 and index < _count and entry_file(index) == _disk_file:
		return _header_height + _disk_room
	return _header_height


# --- Entries and heights ----------------------------------------------------


func _reset() -> void:
	_shape = PackedInt64Array()
	_count = 0
	_cache.clear()
	_paths = PackedStringArray()
	_entry_of.clear()
	_file_of_path.clear()
	_measured.clear()
	_ready_height.clear()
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
	_conflict_stop = {}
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
	var row: PackedInt64Array = session.stream_shape(host, index, 1)
	if row.size() != SHAPE or int(row[SHAPE_FILE]) != file:
		_read_entries()
		return
	for at: int in SHAPE:
		_shape[index * SHAPE + at] = row[at]
	_cache.erase(index)
	_remeasure([index])
	var panel: DiffPanel = panel_of_entry(index)
	if panel != null:
		_fill(panel, index)
	_strip.invalidate()
	if not _pending.is_empty() and int(_pending["file"]) == file:
		_pending["changed"] = true
	_run_pending()


## Reads every entry's numbers; a new generation (another commit, the mode
## switched) starts at the top with fresh panels.
func _read_entries() -> void:
	var generation: int = session.stream_generation(host)
	var anchor: Vector2 = _anchor()
	var fresh: bool = generation != _generation
	# The first cards of a generation that had none yet (a shelf's files
	# arriving): the host's selection goes to the top, as on a fresh read,
	# rather than the first card's file selecting itself.
	var first_cards: bool = not fresh and _count == 0
	if fresh:
		for index: int in _shown.keys():
			_release(index)
		_measured.clear()
		_ready_height.clear()
		_bar_room.clear()
		_generation = generation
		_window = Vector2i(-1, -1)
		# Another commit or the mode switched: a waiting step and the Find
		# bar end.
		_pending = {}
		_change_stop = {}
		_conflict_stop = {}
		_find.close()
		set_find_current(-1, Vector4i(-1, 0, 0, 0))
	# A card asked for past the scroll's end keeps being asked for where
	# its file moves (Undo choice's card, resolved again).
	var wanted_file: int = entry_file(_wanted_entry) if not fresh and _wanted_entry >= 0 and _wanted_entry < _count \
			and is_file_entry(_wanted_entry) else -1
	_shape = session.stream_shape(host, 0, session.stream_entry_count(host))
	_count = floori(_shape.size() / float(SHAPE))
	_cache.clear()
	# Changes' files keep their indices and paths while the mode is on:
	# only new files' paths are read.
	if fresh or host != "changes":
		_paths = PackedStringArray()
		_file_of_path.clear()
	var known: int = _paths.size()
	var paths: PackedStringArray = session.stream_paths(host, known)
	_paths.append_array(paths)
	for at: int in paths.size():
		_file_of_path[paths[at]] = known + at
	_entry_of.clear()
	for index: int in _count:
		var file: int = int(_shape[index * SHAPE + SHAPE_FILE])
		if file >= 0:
			_entry_of[file] = index
	if wanted_file >= 0:
		_wanted_entry = int(_entry_of.get(wanted_file, -1))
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
	if fresh or first_cards:
		_offset = 0.0
		_wanted_entry = -1
		_top_entry = -1
	else:
		_restore_anchor(anchor)
	for index: int in _shown:
		_fill(_shown[index], index)
	if fresh or (first_cards and _count > 0):
		# Before the first layout, so the list's selection scrolls the new
		# stream instead of the stream's top selecting its first file.
		entries_read.emit(true)
	_layout()
	if not fresh and not (first_cards and _count > 0):
		entries_read.emit(false)
	_run_pending()


## The file (or group row) at the top of the view and how far into it.
func _anchor() -> Vector2:
	var index: int = entry_at_offset(_offset)
	_anchor_next = -1
	if index < 0:
		return Vector2(-1, 0)
	for next: int in range(index + 1, _count):
		if is_file_entry(next):
			_anchor_next = entry_file(next)
			break
	var key: int = entry_file(index) if is_file_entry(index) else -2 - index
	return Vector2(key, _offset - _tops[index])


func _restore_anchor(anchor: Vector2) -> void:
	if _wanted_entry >= 0 and _wanted_entry < _count:
		_offset = clampf(_tops[_wanted_entry], 0.0, max_scroll_offset())
		if _tops[_wanted_entry] <= max_scroll_offset() + 0.5:
			_wanted_entry = -1
		return
	_wanted_entry = -1
	var key: int = int(anchor.x)
	var index: int = int(_entry_of.get(key, -1)) if key >= 0 else (-2 - key if key <= -2 else -1)
	if index < 0 and key >= 0 and _entry_of.has(_anchor_next):
		# The top card went: the next one comes to the top.
		index = _entry_of[_anchor_next]
		anchor.y = 0.0
	if index < 0 or index >= _count:
		_offset = clampf(_offset, 0.0, max_scroll_offset())
		return
	_offset = clampf(_tops[index] + minf(anchor.y, maxf(0.0, entry_height(index) - 1.0)), 0.0, max_scroll_offset())
	# The top card moved past the scroll's end (the list reordered under
	# it): it keeps being asked for where it moves next, as a card scrolled
	# to past the end is (Undo choice's card, resolved, then conflicted
	# again).
	if is_file_entry(index) and _tops[index] > max_scroll_offset() + 0.5:
		_wanted_entry = index


func _recompute_tops() -> void:
	_split_mode = Core.diff_mode("text") == "split"
	_tops.resize(_count + 1)
	var y: float = 0.0
	for i: int in _count:
		_tops[i] = y
		y += _entry_height(i)
	_tops[_count] = y
	_strip.invalidate()


## Measures entries `indices` again, keeping the top of the view in place.
func _remeasure(indices: Array[int]) -> void:
	var anchor: Vector2 = _anchor()
	var changed: bool = false
	for index: int in indices:
		if index >= 0 and index < _count and not is_equal_approx(_entry_height(index), entry_height(index)):
			changed = true
	if not changed:
		return
	_recompute_tops()
	_restore_anchor(anchor)
	_layout()


func _remeasure_all() -> void:
	if _count == 0:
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
	if not is_file_entry(index):
		return _group_height
	if entry_collapsed(index):
		return _header_height
	return _head(index) + _body_height(index)


func _body_height(index: int) -> float:
	var at: int = index * SHAPE
	var file: int = int(_shape[at + SHAPE_FILE])
	var state: int = int(_shape[at + SHAPE_STATE])
	var message: float = _message_height
	if state != 2:
		if state == 3:
			return message
		var guess: int = int(_shape[at + (SHAPE_ESTIMATE_SPLIT if _split_mode else SHAPE_ESTIMATE)])
		return guess * _row_height + float(_bar_room.get(file, 0.0)) if guess > 0 else message
	var info: Dictionary = session.slot_diff_info(_slot(file))
	if String(info.get("state", "")) == "loading" and _ready_height.has(file):
		return _ready_height[file]
	var height: float = message
	match DiffPanel.body_kind(info):
		"lines":
			height = _line_rows(info) * _row_height + float(_bar_room.get(file, 0.0))
			if info.has("conflict_bar"):
				height += _side_bar_room
		"image":
			height = _image_height(info)
		"message":
			if DiffPanel.previews_conflict(info):
				# Its sizes and previews: measured once shown (`_measure_card`).
				height = _measured[file] if _measured.has(file) else message + _preview_room
		"preview":
			height = _measured[file] if _measured.has(file) else maxf(message, maxi(0, int(_shape[at + SHAPE_ROWS])) * _row_height)
	_ready_height[file] = height
	return height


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
	_strip.visible = _count > 0
	var strip_width: float = _strip.column_width() if _strip.visible else 0.0
	_strip.offset_left = -strip_width
	_strip.queue_redraw()
	var width: float = size.x - strip_width
	var wanted: Dictionary[int, bool] = {}
	var first: int = entry_at_offset(_offset)
	var last: int = first
	if first >= 0:
		var index: int = first
		while index < _count and _tops[index] < _offset + height:
			last = index
			if is_file_entry(index):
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
	var collapsed: bool = entry_collapsed(index)
	var head: float = _header_height if collapsed else _head(index)
	var y: float = card_top
	if card_top < 0.0 and not collapsed:
		# The header stays at the top until the card's end pushes it up.
		y = minf(0.0, card_bottom - head)
	var bottom: float = minf(card_bottom, height)
	panel.position = Vector2(0.0, y)
	panel.set_card_top_line(y > 0.0)
	# Pushed up to its card's end, the header's own bottom line would sit on
	# the next header's top line.
	panel.set_card_pushed(card_bottom - y <= head)
	panel.size = Vector2(width, maxf(head, bottom - y))
	panel.show()
	# Sized now, so the lines' view has its page before it is driven.
	panel.notification(Container.NOTIFICATION_SORT_CHILDREN)
	var full: float = card_bottom - card_top - head
	var inner: float = maxf(0.0, y - card_top)
	panel.set_card_slice(inner, maxf(full, 0.0))
	panel.view().drive_scroll_offset(inner)


## Shows entry `index`'s file in `panel`: its info, its collapsed state, and
## a clean panel when it showed another file.
func _fill(panel: DiffPanel, index: int) -> void:
	var data: Dictionary = _current(index)
	if data.is_empty():
		# The host's list moved on and the stream reads it next poll.
		return
	var file: int = int(data["file"])
	var card: Dictionary = _card_of.get(panel, {})
	if int(card.get("file", -1)) != file or int(card.get("generation", -1)) != _generation:
		panel.clear()
		if panel.view().editor != null:
			panel.view().editor.reset()
	_card_of[panel] = {"file": file, "slot": String(data["slot"]), "generation": _generation}
	if panel.view().editor != null:
		panel.view().editor.slot = String(data["slot"])
	panel.show_collapsed(bool(data.get("collapsed", false)))
	panel.view().find_current = _find_current if file == _find_file else Vector4i(-1, 0, 0, 0)
	var info: Dictionary = session.slot_diff_info(String(data["slot"]))
	_show_pick(panel, data, info)
	if String(info.get("state", "none")) == "none":
		# Not read yet (collapsed, or just come into the window): the header
		# from the entry, the body loading.
		info = {"state": "loading", "kind": "commit", "path": data.get("path", ""),
			"original_path": data.get("original_path", ""), "code": data.get("code", ""),
			"additions": data.get("additions", 0), "deletions": data.get("deletions", 0),
			"count_lines": data.get("count_lines", true),
			"message": data.get("message", false)}
	if info_hook.is_valid():
		info = info_hook.call(panel, info)
	panel.show_info(info)
	_show_draft(panel, index, String(data["slot"]))
	if DiffPanel.previews_conflict(info):
		_measure_card.call_deferred(panel)
	card_shown.emit(panel)


## A binary image conflict card's height as its panel lays it out: the
## message's room around its icon, text, sizes, previews and buttons.
func _measure_card(panel: DiffPanel) -> void:
	var file: int = file_of(panel)
	if file < 0 or not _live(panel):
		return
	var shown: float = maxf(_message_height, panel.card_content_height() + _row_height * 2.0)
	if not is_equal_approx(float(_measured.get(file, -1.0)), shown):
		_measured[file] = shown
		_remeasure([entry_of_file(file)])


## A card's check box and line boxes (`pickable_cards`): the file's box as
## the list draws it (dimmed on a conflicted or locked file, none on an
## ignored one), and line boxes where its lines take ticks. A card loading
## again keeps its last diff and so its line boxes until the new one lands.
func _show_pick(panel: DiffPanel, data: Dictionary, info: Dictionary) -> void:
	if not pickable_cards:
		return
	panel.view().pickable = bool(info.get("pickable", false))
	panel.view().group_label = group_label
	if panel.card_check() != null:
		panel.card_check().group_label = group_label
	if bool(data.get("ignored", false)) or bool(data.get("orphan", false)):
		panel.show_card_pick("")
		return
	var conflicted: bool = bool(data.get("conflicted", false))
	var pick: String = "none" if conflicted else String(data.get("pick", "none"))
	var locked: bool = conflicted or bool(data.get("locked", false))
	var tip: String = tr("Conflicted: resolve before committing") if conflicted \
			else "" if locked else (tr("Leave out") if pick == "all" else tr("Include"))
	panel.show_card_pick(pick, locked, tip)


## The ticks changed: the cards on screen and the group rows read their
## check boxes and line boxes again; the others when they come into view.
func refresh_picks() -> void:
	if not pickable_cards or session == null:
		return
	_cache.clear()
	for index: int in _shown:
		_fill(_shown[index], index)
		_shown[index].view().invalidate()
	queue_redraw()


## Entry `index` whole: read when first asked for since the entries or
## the ticks changed.
func _current(index: int) -> Dictionary:
	var data: Dictionary = _cache.get(index, {})
	if not data.is_empty() or session == null:
		return data
	var rows: Array = session.stream_entries(host, index, 1)
	if rows.is_empty():
		return data
	data = rows[0]
	if int(data.get("file", -1)) != entry_file(index):
		return {}
	_cache[index] = data
	return data


func _ask_window(first: int, last: int) -> void:
	# A screen above and below loads ahead.
	var ahead: int = maxi(4, last - first + 1)
	var from: int = maxi(0, first - ahead)
	var to: int = mini(_count - 1, last + ahead)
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
	while index < _count and _tops[index] < _offset + size.y:
		if not is_file_entry(index):
			var data: Dictionary = _current(index)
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
		if typeable_cards:
			var editor: DiffEditing = DiffEditing.new(panel.view())
			editor.session = session
			editor.ask_leave = func(proceed: Callable, cancelled: Callable) -> void:
				_ask_leave(proceed, cancelled)
			editor.cross_host = func(forward: bool, column: int) -> void:
				_cross_text(panel, forward, column)
			panel.view().editor = editor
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
			OpenWith.open_side(self, slot_of(panel), side))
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
	panel.path_links = true
	panel.path_clicked.connect(func(path: String, label: Control, rect: Rect2) -> void:
		if _live(panel):
			path_clicked.emit(panel, path, label, rect))
	panel.folder_menu_requested.connect(func(folder: String, at: Vector2) -> void:
		if _live(panel):
			folder_menu_requested.emit(panel, folder, at))
	panel.card_pick_toggled.connect(func(include: bool) -> void:
		if _live(panel):
			pick_toggled.emit(PackedStringArray([path_of(panel)]), include))
	panel.card_action.connect(func(id: String) -> void:
		if _live(panel):
			card_action.emit(panel, id))
	panel.disk_action.connect(func(id: String) -> void:
		if _live(panel):
			disk_action.emit(panel, id))
	panel.base_requested.connect(func(shown: bool) -> void:
		if _live(panel):
			base_requested.emit(panel, shown))
	panel.conflict_step_requested.connect(func(forward: bool) -> void:
		if _live(panel):
			conflict_step_requested.emit(panel, forward))
	panel.conflict_changes_requested.connect(func(on: bool) -> void:
		if _live(panel):
			conflict_changes_requested.emit(panel, on))
	panel.header_panel().gui_input.connect(_on_header_wheel.bind(panel))
	var view: DiffView = panel.view()
	view.reveal_host = func(top: float, bottom: float) -> void:
		var index: int = entry_of_file(file_of(panel))
		if index >= 0:
			var body: float = _tops[index] + _head(index)
			_reveal(body + top, body + bottom)
	view.scroll_by_host = func(dy: float) -> void: set_scroll_offset(_offset + dy)
	view.pick_clicked.connect(func(lines: PackedInt32Array, include: bool) -> void:
		if _live(panel) and pickable_cards:
			lines_picked.emit(slot_of(panel), lines, include))
	view.row_activated.connect(func(_row: int) -> void:
		if _live(panel) and pickable_cards:
			lines_activated.emit(panel))
	view.edge_crossed.connect(func(forward: bool) -> void: _cross(panel, forward))
	view.block_action.connect(func(block: int, action: String) -> void:
		if _live(panel):
			block_action.emit(panel, block, action))
	view.undo_choice_requested.connect(func() -> void:
		if _live(panel):
			undo_choice_requested.emit(panel))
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
	return entry_top(entry_of_file(file)) + _head(entry_of_file(file)) + row * _row_height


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
	var head: float = _head(entry_of_file(file))
	var body: float = entry_top(entry_of_file(file)) + head
	var inside: float = _offset + head - body
	return int(inside / _row_height) if inside >= 0.0 else -1


## Next (`forward`) or previous change across files, wrapping: the next
## change block of the card F7 is in, else the next file's first (its top
## when it has none; a Markdown preview's changed blocks).
func step_change(forward: bool) -> void:
	if session == null or _count == 0:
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
	while index >= 0 and index < _count and not is_file_entry(index):
		index += 1 if forward else -1
	if index < 0 or index >= _count:
		index = 0
		while index < _count and not is_file_entry(index):
			index += 1
		if index >= _count:
			return Vector2i(-1, -1)
	var file: int = entry_file(index)
	var row: int = row_at_top(file) if _has_lines(index) else -1
	# A block starting on the first row shown is still ahead going forward.
	return Vector2i(file, row - 1 if forward and row >= 0 else row)


func _ask_change(file: int, from_row: int, forward: bool) -> void:
	var split: bool = Core.diff_mode("text") == "split"
	var step: Dictionary = session.stream_change_step(host, _generation, file, from_row, split, forward)
	if step.is_empty():
		return
	var to: int = int(step["file"])
	if to != file and typeable_cards:
		# Into another card while one has unsaved typing: asked first.
		guard_card(to, func() -> void: _change_to(step, forward))
		return
	_change_to(step, forward)


func _change_to(step: Dictionary, forward: bool) -> void:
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


# --- Conflicts (the `changes` host) ----------------------------------------


## Whether entry `index` is a conflicted file's card.
func entry_conflicted(index: int) -> bool:
	return is_file_entry(index) and (_shape[index * SHAPE + SHAPE_FLAGS] & FLAG_CONFLICTED) != 0


## F8: the next (`forward`) or previous conflict block, in the card it is in
## or the next conflicted card (skipping the others, wrapping); into another
## card while one has unsaved typing, asked first unless `ask` is false.
## From card `from_file`'s top when given (a choice that left it no block).
func step_conflict(forward: bool, ask: bool = true, from_file: int = -1) -> void:
	if session == null or _count == 0:
		return
	var origin: Vector2i = Vector2i(from_file, -1) if from_file >= 0 and entry_of_file(from_file) >= 0 \
			else _conflict_origin(forward)
	if origin.x >= 0:
		_ask_conflict(origin.x, origin.y, forward, ask)


## Card `file`'s first conflict block (its top for a card without blocks),
## with the cursor on its header: Open resolver, a choice that left a card.
func open_conflict(file: int) -> void:
	if session != null and entry_of_file(file) >= 0:
		_ask_conflict(file, -2, true, false)


## The file and row F8 steps from: the last stop while the view hasn't
## moved, else the focused conflicted card's cursor, else the card at the
## top of the view.
func _conflict_origin(forward: bool) -> Vector2i:
	if not _conflict_stop.is_empty() and is_equal_approx(float(_conflict_stop["offset"]), _offset) \
			and entry_of_file(int(_conflict_stop["file"])) >= 0:
		var stop: int = int(_conflict_stop["file"])
		var stopped: DiffPanel = panel_of_file(stop)
		var at: int = stopped.view().cursor if stopped != null and stopped.view().cursor >= 0 \
				else int(_conflict_stop["row"])
		return Vector2i(stop, at)
	var focus: Control = get_viewport().gui_get_focus_owner() if is_inside_tree() else null
	for panel: DiffPanel in _shown.values():
		if focus != null and panel.view() == focus and entry_conflicted(entry_of_file(file_of(panel))):
			return Vector2i(file_of(panel), panel.view().cursor)
	var index: int = top_entry()
	while index >= 0 and index < _count and not is_file_entry(index):
		index += 1
	if index < 0 or index >= _count:
		index = 0
		while index < _count and not is_file_entry(index):
			index += 1
		if index >= _count:
			return Vector2i(-1, -1)
	var file: int = entry_file(index)
	var row: int = row_at_top(file) if _has_lines(index) else -1
	return Vector2i(file, row - 1 if forward and row >= 0 else row)


func _ask_conflict(file: int, from_row: int, forward: bool, ask: bool) -> void:
	var split: bool = Core.diff_mode("text") == "split"
	var step: Dictionary = session.stream_conflict_step(host, _generation, file, from_row, split, forward)
	if step.is_empty():
		return
	var to: int = int(step["file"])
	if ask and to != file and typeable_cards:
		guard_card(to, func() -> void: _conflict_to(step, forward))
		return
	_conflict_to(step, forward)


func _conflict_to(step: Dictionary, forward: bool) -> void:
	var to: int = int(step["file"])
	var row: int = int(step["row"])
	if row == -2 or not card_ready(to):
		# A card shown but its resolver read again: its next change.
		var reloading: bool = card_ready(to)
		var generation_now: int = _generation
		when_card_ready(to, func() -> void:
			if _generation == generation_now:
				_ask_conflict(to, -2, forward, false), reloading)
		return
	var index: int = entry_of_file(to)
	if row >= 0 and _has_lines(index):
		center_card_row(to, row)
		var panel: DiffPanel = panel_of_entry(index)
		if panel == null:
			_layout()
			panel = panel_of_entry(index)
		if panel != null:
			panel.view().grab_focus()
			panel.view().select_only(row)
	else:
		scroll_to_entry(index)
	selected_file = to
	_conflict_stop = {"file": to, "row": row, "offset": _offset}


## The panel of the card showing path `path`'s file, or null.
func panel_of_path(path: String) -> DiffPanel:
	return panel_of_file(file_of_path(path))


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
			var rect: Rect2 = Rect2(0.0, entry_y(index), size.x, _group_height)
			if pickable_cards and _painter.is_on_pick(rect, mouse.position):
				group_pick_toggled.emit(String(data["name"]), String(_current(index).get("pick", "none")) != "all")
			else:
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
	_message_height = float(get_theme_constant(&"message_height", THEME_TYPE))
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
		_disk_room = probe.card_disk_room()
		_side_bar_room = probe.side_bar_height()
		_preview_room = probe.card_preview_room()
