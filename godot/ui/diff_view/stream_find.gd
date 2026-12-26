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
##
## In Changes' cards (`replace_toast` set, cards that take typing), Ctrl+H
## shows the replace row: Replace replaces the current match through its
## card's draft and goes on to the next, stepping over matches on
## removed lines and in open conflict blocks; Replace all
## (`RepoSession.stream_replace_all`) writes every match counted so far in
## the cards' files on disk, as one Edit → Undo step, after asking about
## those with unsaved edits (`clear_unsaved`), and says in a toast how many it replaced in how many
## files, with those left on removed lines and in conflict blocks (and, while
## the count was not done or capped, that more may be left).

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
## The card's file `_left_at` is in.
var _left_in: int = -1
## A step is landing (or has landed) since the text changed.
var _landed: bool = false
## `func(job: int, partial: bool) -> void`: shows what Replace all's `job`
## did (`RepoSession.search_replaced`; `partial`: the count it took was not
## done or capped).
var replaced_all: Callable = Callable()
## `func(run: Callable) -> void`: runs `run` once no unsaved edits are in the
## way of Replace all (`UnsavedEdits.clear`).
var clear_unsaved: Callable = func(run: Callable) -> void: run.call()
## After a Replace: the card's file and the draft position the next match
## is looked for from, once its rows show the edit; file -1 for none.
var _replaced_at: Vector3i = Vector3i(-1, 0, 0)
## The Replace all job running (-1: none), and whether the count it took
## was not done or capped.
var _replace_job: int = -1
var _replace_partial: bool = false

## How long Replace waits for a card's draft to be read, at most.
const DRAFT_WAIT_MS: int = 3000


func setup_stream(stream: DiffStream) -> void:
	_stream = stream


func session() -> RepoSession:
	return _stream.session if _stream != null else null


func can_open() -> bool:
	return _stream != null and _stream.is_visible_in_tree() and _stream.entry_count() > 0 and session() != null


## Whether the cards' files take replacing: Changes' cards, which take
## typing.
func can_replace() -> bool:
	return replace_toast.is_valid() and _stream != null and _stream.typeable_cards and can_open()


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
## selection, else the word at its caret (`DiffFind.text_to_find`), else the
## last text, selected; finds it from that card's caret,
## else from the top of the view.
func open() -> void:
	if not can_open():
		return
	var text: String = last_text
	_from = _view_origin()
	var panel: DiffPanel = _focused_card()
	if panel != null:
		var view: DiffView = panel.view()
		text = DiffFind.text_to_find(view, _left_at if _left_in == _stream.file_of(panel) else Vector3i(-1, 0, 0))
		var caret: Vector2i = view.selection_caret()
		if view.has_selection():
			var ends: Array[Vector2i] = [view.selection_anchor(), view.selection_caret()]
			ends.sort()
			caret = ends[0]
		if caret.x >= 0:
			_from = Vector4i(_stream.file_of(panel), caret.x, view.selection_side(), caret.y)
	_note_caret(panel)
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


## Notes where the caret of `panel` is, as Find's own doing (`_left_at`).
func _note_caret(panel: DiffPanel) -> void:
	_left_in = _stream.file_of(panel) if panel != null else -1
	_left_at = caret_spot(panel.view()) if panel != null else Vector3i(-1, 0, 0)


## Closes the bar: the matches go, the caret goes to the current match.
func close() -> void:
	if not visible:
		return
	hide()
	_replace_row.hide()
	_replaced_at = Vector3i(-1, 0, 0)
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
			_note_caret(panel)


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
	_go(found, forward, 0)


## Replaces the current match through its card's draft and goes on to the
## next; a match not on a file's lines (a removed line, an open conflict
## block, a Markdown preview), or none shown yet, is stepped over first.
func replace_one() -> void:
	if not is_replacing() or not can_replace() or _count <= 0:
		return
	var panel: DiffPanel = _stream.panel_of_file(_file) if _file >= 0 and not _preview_stop else null
	var line: int = -1
	if panel != null and panel.view().editor != null and _current.x >= 0 \
			and _current.y == panel.view().edit_side():
		line = panel.view().editable_line(_current.x)
	if line < 0:
		_step_to_file_line()
		return
	var file: int = _file
	var at: Vector4i = _current
	var view: DiffView = panel.view()
	var template: String = _replace_field.text()
	view.editor.claim(func() -> void: _replace_in(file, view, line, at, template))


## Replaces match `at` (on draft line `line`) of file `file`'s card once its
## draft is read, then waits for its rows to show the edit.
func _replace_in(file: int, view: DiffView, line: int, at: Vector4i, template: String) -> void:
	var target: RepoSession = session()
	var deadline: int = Time.get_ticks_msec() + DRAFT_WAIT_MS
	while target != null and not bool(target.draft_status().get("ready", false)):
		if Time.get_ticks_msec() > deadline or not is_replacing() or not is_inside_tree():
			return
		await get_tree().process_frame
	if target == null or target != session() or file != _file or at != _current:
		return
	var result: Dictionary = target.draft_replace_found(template, false, line, at.z, at.w, Vector2i(line, at.z))
	if int(result.get("replaced", 0)) <= 0:
		step(true)
		return
	var caret: Vector2i = result["caret"]
	_replaced_at = Vector3i(file, caret.x, caret.y)
	view.lines_shown.connect(func(_keep: bool) -> void: _go_on_after_replace(), CONNECT_ONE_SHOT)
	# The rows may not reload (the text came out the same): go on anyway.
	get_tree().create_timer(DiffEditing.ROWS_WAIT_SEC).timeout.connect(_go_on_after_replace)


## A Replace landed: on to the next match after the replacement.
func _go_on_after_replace() -> void:
	if _replaced_at.x < 0 or not visible or session() == null:
		_replaced_at = Vector3i(-1, 0, 0)
		return
	var file: int = _replaced_at.x
	var panel: DiffPanel = _stream.panel_of_file(file)
	var row: int = -1
	if panel != null and panel.view().editor != null:
		row = panel.view().editor.row_of(_replaced_at.y)
	var from: Vector4i = Vector4i(file, row, panel.view().edit_side(), _replaced_at.z) if row >= 0 \
			else Vector4i(file, _current.x, _current.y, _current.w)
	_replaced_at = Vector3i(-1, 0, 0)
	_recount()
	if _count <= 0:
		_clear_current()
		_show_count()
		return
	_go(session().stream_find_step(_stream.host, _stream.stream_generation(), from.x, from.y, from.z, from.w,
			_split(), true), true, 0)


## Steps on to the next match on a file's lines, as long as the steps land
## at once (one into a card not loaded yet stops there).
func _step_to_file_line() -> void:
	for i: int in _count:
		var was: Vector2i = Vector2i(_file, _index)
		step(true)
		if Vector2i(_file, _index) == was or _on_file_line():
			return


## Whether the current match is on its card's file's lines.
func _on_file_line() -> bool:
	var panel: DiffPanel = _stream.panel_of_file(_file) if _file >= 0 and not _preview_stop else null
	return panel != null and _current.x >= 0 and _current.y == panel.view().edit_side() \
			and panel.view().editable_line(_current.x) >= 0


## Replaces every match counted so far in the cards' files, on disk (one
## Edit → Undo step), after the question about their unsaved edits.
func replace_all() -> void:
	if not is_replacing() or not can_replace() or _count <= 0 or _replace_job >= 0:
		return
	clear_unsaved.call(_start_replace_all)


func _start_replace_all() -> void:
	var target: RepoSession = session()
	if target == null or not visible:
		return
	# A count still running (a discarded card counted again) is waited for
	# a moment, so its files are not left out.
	var deadline: int = Time.get_ticks_msec() + DRAFT_WAIT_MS
	while not bool(target.stream_find_info(_stream.host).get("done", true)) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
		if target != session() or not is_replacing():
			return
	_recount()
	var job: int = target.stream_replace_all(_replace_field.text())
	if job < 0:
		return
	_replace_job = job
	_replace_partial = _partial or _capped
	if not target.job_finished.is_connected(_on_job_finished):
		target.job_finished.connect(_on_job_finished)


func _on_job_finished(job: int, _label: String, ok: bool, error: Dictionary) -> void:
	if job != _replace_job:
		return
	_replace_job = -1
	var target: RepoSession = session()
	if not replace_toast.is_valid() or target == null:
		return
	if not ok:
		replace_toast.call(tr("Replace failed"), String(error.get("message", "")))
		return
	if replaced_all.is_valid():
		replaced_all.call(job, _replace_partial)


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
		# Find leaves it.
		var editor: DiffEditing = panel.view().editor
		if editor != null and _current.x >= 0:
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
	_update_replace_buttons()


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
	_replace_spacer.custom_minimum_size.x = _close.get_combined_minimum_size().x
	size = Vector2(width, get_combined_minimum_size().y)
	position = Vector2(maxf(margin, _stream.size.x - strip - margin - width), _stream.header_height() + margin)
