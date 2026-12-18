class_name StreamFind
extends DiffFind
## Find in History's All files mode: `DiffFind`'s bar over a `DiffStream`,
## at its top-right corner under the sticky header, finding in every file of
## the commit (`RepoSession.set_stream_find`). The count ("3/120") is the
## current match's place across the commit (`stream_find_ordinal`) over the
## matches counted so far (`stream_find_info`; "+" while counting or
## capped); its tooltip says how many files over the size limit were not
## searched (until Load anyway).
##
## Typing lands on the first match from the focused card's caret (else the
## top of the view). Steps (`stream_find_step`) go across files and wrap: a
## step into a collapsed card, a closed Folded files group or a card not
## loaded yet reveals it and waits for its diff (`DiffStream.
## when_card_ready`); one in a collapsed gap opens it first. A Markdown card
## shown as Preview is one stop at its top, counted at its first match.
## Escape (or ✕) closes it; another commit, One file mode or hiding the
## stream closes it too.

var _stream: DiffStream = null
## The current match's file (-1: none) and its place across the commit.
var _file: int = -1
var _ordinal: int = -1
var _too_large: int = 0
## The current stop is a Markdown preview card's top.
var _preview_stop: bool = false
## Where a new text is looked for from: `(file, row, side, column)`; row -1
## for the file's top, column -1 for the row's start.
var _from: Vector4i = Vector4i(-1, -1, 0, -1)
## A step is landing (or has landed) since the text changed.
var _landed: bool = false


func setup_stream(stream: DiffStream) -> void:
	_stream = stream


func session() -> RepoSession:
	return _stream.session if _stream != null else null


func can_open() -> bool:
	return _stream != null and _stream.is_visible_in_tree() and _stream.entry_count() > 0 and session() != null


## The current match's file, or -1.
func current_file() -> int:
	return _file


## Whether the current stop is a Markdown preview card's top.
func at_preview() -> bool:
	return _preview_stop


## The current match `(row, side, start, end)` in its card.
func current_match() -> Vector4i:
	return _current


## Opens the bar (or focuses it again) with the focused card's one-line
## selection, else the last text, selected; finds it from that card's caret,
## else from the top of the view.
func open() -> void:
	if not can_open():
		return
	var text: String = last_text
	_from = _view_origin()
	var panel: DiffPanel = _focused_card()
	if panel != null:
		var view: DiffView = panel.view()
		var selected: String = view.selected_text()
		if not selected.is_empty() and not selected.contains("\n"):
			text = selected
		var caret: Vector2i = view.selection_caret()
		if view.has_selection():
			var ends: Array[Vector2i] = [view.selection_anchor(), view.selection_caret()]
			ends.sort()
			caret = ends[0]
		if caret.x >= 0:
			_from = Vector4i(_stream.file_of(panel), caret.x, view.selection_side(), caret.y)
	var was_open: bool = visible
	show()
	_layout()
	if not was_open:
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
	var file: int = _file
	var current: Vector4i = _current
	_clear_current()
	_count = -1
	if _stream != null:
		_stream.cancel_pending()
		_stream.strip().finding = false
		_stream.strip().find_position = -1.0
	_pattern_error = ""
	_error_label.hide()
	var target: RepoSession = session()
	if target != null:
		target.set_stream_find(_stream.host, "", {})
	if _stream != null:
		_stream.reload_found()
		var panel: DiffPanel = _stream.panel_of_file(file) if file >= 0 else null
		if panel != null and current.x >= 0:
			panel.view().grab_focus()
			panel.view().set_text_selection(Vector2i(current.x, current.z), Vector2i(current.x, current.z), false, current.y)


## Goes to the next match (`forward`) or the previous one, across files,
## wrapping.
func step(forward: bool) -> void:
	if not visible or _count <= 0 or session() == null:
		return
	if _file < 0:
		_land_from(_from, forward)
		return
	var split: bool = _split()
	var found: Dictionary
	if _preview_stop:
		# Past the card's other matches: its end going forward, its start back.
		found = session().stream_find_step(_stream.host, _stream.stream_generation(), _file, 1 << 30 if forward else 0, 0,
				-1 if forward else 0, split, forward)
	else:
		found = session().stream_find_step(_stream.host, _stream.stream_generation(), _file, _current.x, _current.y,
				_current.z + 1 if forward else _current.z, split, forward)
	# Into another card while one has unsaved typing: asked first.
	_stream.guard_card(int(found.get("file", -1)), func() -> void: _go(found, forward, 0))


func count_changed() -> void:
	if not visible:
		return
	_recount()
	if not _landed and _count > 0:
		_land()
	else:
		_show_count()


func _on_changed() -> void:
	last_text = _field.text()
	last_options = _field.options()
	_apply(true)
	_land()


func _on_done() -> void:
	var panel: DiffPanel = _stream.panel_of_file(_file) if _file >= 0 else null
	if panel != null:
		panel.view().grab_focus()
		# A card that takes typing: the caret at the match, as One file's
		# Find leaves it (not when another card has unsaved typing: only
		# F3's step asks about that, not the first match a search shows).
		var editor: DiffEditing = panel.view().editor
		if editor != null and _current.x >= 0 \
				and (editor.editable() or not bool(session().draft_status().get("dirty", false))):
			panel.view().set_text_selection(Vector2i(_current.x, _current.z), Vector2i(_current.x, _current.w),
					false, _current.y)
			panel.view().editor.pointer_selected()


func _apply(reload: bool) -> void:
	var target: RepoSession = session()
	if target == null:
		return
	var options: Dictionary = {}
	for id: String in _field.options():
		options[id] = true
	_pattern_error = target.set_stream_find(_stream.host, _field.text(), options)
	_stream.cancel_pending()
	_clear_current()
	_stream.strip().finding = not _field.text().is_empty()
	if reload:
		_stream.reload_found()
	_recount()


func _land() -> void:
	_landed = false
	_clear_current()
	if _field.text().is_empty():
		_show_count()
		return
	_land_from(_from, true)


## Lands on the first match at or after `from` (`(file, row, side, column)`).
func _land_from(from: Vector4i, forward: bool) -> void:
	var target: RepoSession = session()
	if target == null or from.x < 0 or _count <= 0:
		_show_count()
		return
	_landed = true
	var found: Dictionary = target.stream_find_step(_stream.host, _stream.stream_generation(), from.x, from.y, from.z, from.w,
			_split(), forward)
	_go(found, forward, 0)


## Shows step `found` (`{file, index}`), loading its card first.
func _go(found: Dictionary, forward: bool, depth: int) -> void:
	if found.is_empty():
		_show_count()
		return
	var file: int = int(found["file"])
	var index: int = int(found["index"])
	if index >= 0 and _stream.card_ready(file):
		_show_match(file, index)
		return
	var generation: int = _stream.stream_generation()
	_stream.when_card_ready(file, func() -> void:
		if not visible or generation != _stream.stream_generation() or session() == null:
			return
		var again: Dictionary = session().stream_find_step(_stream.host, generation, file, -2, 0, -1, _split(), forward)
		if again.is_empty():
			_show_count()
		elif int(again["file"]) == file and int(again["index"]) >= 0:
			_show_match(file, int(again["index"]))
		elif depth < 4:
			# Its matches went (counted before it loaded): on to the next.
			_go(again, forward, depth + 1))


## Makes match `index` of file `file`'s card the current one and shows it;
## one in a collapsed gap opens the gap first.
func _show_match(file: int, index: int) -> void:
	var target: RepoSession = session()
	if _stream.is_preview(file):
		_file = file
		_index = 0
		_preview_stop = true
		_current = Vector4i(-1, 0, 0, 0)
		_stream.set_find_current(-1, _current)
		_stream.scroll_to_file(file)
		_ordinal = target.stream_find_ordinal(_stream.host, _stream.stream_generation(), file, 0, _split())
		_stream.strip().find_position = _stream.strip().y_of(_stream.entry_top(_stream.entry_of_file(file))) \
				/ maxf(1.0, _stream.strip().size.y)
		_show_count()
		return
	var card: String = _stream.slot_of_file(file)
	var found: Dictionary = target.find_match(card, _split(), index)
	if found.is_empty():
		_show_count()
		return
	if int(found["gap"]) >= 0:
		var generation: int = _stream.stream_generation()
		_stream.when_card_ready(file, func() -> void:
			if visible and generation == _stream.stream_generation():
				_show_match(file, index), true)
		target.find_reveal(card, int(found["gap"]), int(found["offset"]))
		return
	_file = file
	_index = index
	_preview_stop = false
	var row: int = int(found["row"])
	_current = Vector4i(row, int(found["side"]), int(found["start"]), int(found["end"]))
	_stream.set_find_current(file, _current)
	_stream.reveal_card_row(file, row, position.y + size.y - _stream.header_height())
	var panel: DiffPanel = _stream.panel_of_file(file)
	if panel != null:
		# Sideways, now that the row is on screen.
		panel.view().reveal_text(row, _current.y, _current.z, _current.w)
	_ordinal = target.stream_find_ordinal(_stream.host, _stream.stream_generation(), file, index, _split())
	_stream.strip().find_position = _stream.strip().y_of(_stream.card_row_y(file, row) + _stream.row_height() / 2.0) \
			/ maxf(1.0, _stream.strip().size.y)
	_show_count()


func _clear_current() -> void:
	_file = -1
	_index = -1
	_ordinal = -1
	_preview_stop = false
	_current = Vector4i(-1, 0, 0, 0)
	if _stream != null:
		_stream.set_find_current(-1, _current)
		_stream.strip().find_position = -1.0


func _recount() -> void:
	var target: RepoSession = session()
	var info: Dictionary = target.stream_find_info(_stream.host) if target != null else {}
	if info.is_empty():
		_count = -1
		_partial = false
		_capped = false
		_too_large = 0
	else:
		_count = int(info.get("total", 0))
		_partial = not bool(info.get("done", true))
		_capped = bool(info.get("capped", false))
		_too_large = int(info.get("too_large", 0))
	if _file >= 0 and _index >= 0 and target != null and not _preview_stop:
		_ordinal = target.stream_find_ordinal(_stream.host, _stream.stream_generation(), _file, _index, _split())
	_stream.strip().invalidate()


func _show_count() -> void:
	if not is_node_ready() or _show_pattern_error():
		return
	if _field.text().is_empty() or _count < 0:
		_field.set_count("")
	elif _count == 0 and not _partial:
		_show_no_matches()
	else:
		var more: String = "+" if _partial or _capped else ""
		var at: String = str(_ordinal + 1) if _file >= 0 and _ordinal >= 0 else "–"
		_field.set_count("%s/%d%s" % [at, _count, more])
	if _too_large > 0 and not _field.count_text().is_empty():
		_field.count_label().tooltip_text = tr("1 file over 2 MB not searched") if _too_large == 1 \
				else tr("%d files over 2 MB not searched") % _too_large
	for button: Button in _match_buttons:
		button.disabled = _count <= 0


## The tooltip the count has now ("" for none), for tests.
func count_tooltip() -> String:
	return _field.count_label().tooltip_text


## Where the stream's top is in the commit: the file at the top of the view
## and its row there.
func _view_origin() -> Vector4i:
	var index: int = _stream.top_entry()
	while index >= 0 and index < _stream.entry_count() and not _stream.is_file_entry(index):
		index += 1
	if index < 0 or index >= _stream.entry_count():
		return Vector4i(-1, -1, 0, -1)
	var file: int = _stream.entry_file(index)
	return Vector4i(file, _stream.row_at_top(file), 0, -1)


## The card whose lines have the keyboard focus, or null.
func _focused_card() -> DiffPanel:
	var focus: Control = get_viewport().gui_get_focus_owner() if is_inside_tree() else null
	for panel: DiffPanel in _stream.shown_panels():
		if focus != null and panel.view() == focus:
			return panel
	return null


func _split() -> bool:
	return Core.diff_mode("text") == "split"


## Lays the bar out again (the stream moved or resized).
func place() -> void:
	if visible:
		_layout()


## At the stream's top-right corner under the sticky header, left of its
## strip.
func _layout() -> void:
	if _stream == null:
		return
	var margin: float = float(get_theme_constant(&"margin", THEME_TYPE))
	var width: float = float(get_theme_constant(&"width", THEME_TYPE))
	var strip: float = _stream.strip().column_width() if _stream.strip().visible else 0.0
	var room: float = _stream.size.x - strip - margin * 2.0
	width = clampf(width, minf(room, 120.0), maxf(room, 120.0))
	size = Vector2(width, get_combined_minimum_size().y)
	position = Vector2(maxf(margin, _stream.size.x - strip - margin - width), _stream.header_height() + margin)
