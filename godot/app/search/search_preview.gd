class_name SearchPreview
extends DiffView
## The file of Search's selected match, as the searched source has it
## (`RepoSession.repo_search_preview_lines`): the diff view's unchanged lines
## with one number column, every match tinted and the selected match's line
## more strongly (`marks`, `current`). Text selects and copies as in any
## diff; a working copy's file takes typing (`editor`, set by `SearchView`).
## With Search's replace row open, a line's matches are struck through with
## their replacement after each (`inserted`), as the results show them: the
## replacements are not the file's text, so the caret steps over them
## (`text_column`, `file_column`) and copying leaves them out.
##
## Find in file (`enable_find`) looks in the file's text, never in a
## replacement. While its bar is open only its matches are tinted (the
## replace row's strikes and replacements stay) and the selected match's line
## has a quiet tint. A strip beside the scroll bar marks the search's matches
## in the file, or Find's while the bar is open; a click scrolls there.

## Whether rows show replacements (the replace row is open), so a line whose
## matches are all replaced by "" still shows them struck through.
var replacing: bool = false

var _strip: MarkStrip = MarkStrip.new()


func _init() -> void:
	super()
	number_columns = 1
	reveals_selection = false
	_strip.visible = false
	_strip.overview_source = _marks
	_strip.jumped.connect(func(fraction: float) -> void:
		set_scroll_offset(fraction * row_count() * row_height() - size.y / 2.0))
	add_child(_strip, false, Node.INTERNAL_MODE_FRONT)


## Adds the find bar over the preview's text.
func setup_find(session_source: Callable) -> void:
	enable_find(session_source, "search")
	find.keeps_place = true
	find.matches_changed.connect(update_strip)


## The strip of matches beside the scroll bar.
func match_strip() -> MarkStrip:
	return _strip


func _finding() -> bool:
	return find != null and find.is_open()


func _session() -> RepoSession:
	return editor.session if editor != null else null


## `buckets` flags for the strip: Find's matches while its bar is open, else
## the search's.
func _marks(buckets: int) -> PackedByteArray:
	var target: RepoSession = _session()
	if target == null:
		return PackedByteArray()
	return target.find_overview("search", false, buckets) if _finding() \
			else target.repo_search_preview_marks(buckets)


## Fetches the strip's marks again. It shows while the file has a match to
## mark, and while the find bar is open.
func update_strip() -> void:
	var target: RepoSession = _session()
	var shown: bool = target != null and row_count() > 0 \
			and (_finding() or target.repo_search_preview_marks(1).has(1))
	if shown != _strip.visible:
		_strip.visible = shown
		_update_h_range()
		if find != null:
			find.relayout()
	_strip.current = _strip_position() if shown else -1.0
	_strip.refresh()
	queue_redraw()


## Where the strip's current mark is: Find's current match, else the
## selected match's line; -1 for none.
func _strip_position() -> float:
	if _finding():
		return _session().find_strip_position("search", false, find.current_index())
	var number: int = int(_session().repo_search_preview_info().get("line", 0))
	return (number - 0.5) / row_count() if number > 0 else -1.0


func _scroll_column_width() -> float:
	return super() + (_strip.strip_width() if _strip.visible else 0.0)


func _draw() -> void:
	if _strip.visible:
		# Beside the scroll bar, which shows and hides with the line count.
		_strip.position = Vector2(size.x - _scroll_column_width(), 0.0)
		_strip.size = Vector2(_strip.strip_width(), size.y)
	super()


## The selected match's line while Find's matches are the ones tinted.
func _line_tint(data: Dictionary) -> Color:
	if _finding() and bool(data.get("current", false)):
		return get_theme_color(&"result_line_bg", SearchResultsList.RESULTS_THEME_TYPE)
	return super(data)


## `text_range` without the replacements.
func own_text(row: int, side: int, from: int, to: int) -> String:
	var text: String = super(row, side, from, to)
	var inserted: PackedInt32Array = row_data(row).get("inserted", PackedInt32Array())
	for i: int in range(inserted.size() - 2, -1, -2):
		var start: int = clampi(inserted[i] - from, 0, text.length())
		text = text.erase(start, clampi(inserted[i + 1] - from, 0, text.length()) - start)
	return text


func reveal_text(row: int, side: int, start: int, end: int) -> void:
	super(row, side, text_column(row, start), text_column(row, end))


## Draft column `column` of `row`'s line as a column of its text: past
## each replacement shown before it (a caret at a match's end shows after
## its replacement, where typed text goes).
func text_column(row: int, column: int) -> int:
	var inserted: PackedInt32Array = row_data(row).get("inserted", PackedInt32Array())
	var at: int = column
	for i: int in range(0, inserted.size() - 1, 2):
		if inserted[i] > at:
			break
		at += inserted[i + 1] - inserted[i]
	return at


## Column `column` of `row`'s shown text as a column of its line: the
## replacements before it left out (one inside a replacement is where it
## starts, the match's end).
func file_column(row: int, column: int) -> int:
	var inserted: PackedInt32Array = row_data(row).get("inserted", PackedInt32Array())
	var at: int = column
	for i: int in range(0, inserted.size() - 1, 2):
		if column <= inserted[i]:
			break
		at -= mini(column, inserted[i + 1]) - inserted[i]
	return at


## Puts the caret on line `line_index` (0-based) and brings it to the middle.
func go_to_line(line_index: int) -> void:
	if row_count() == 0:
		return
	var row: int = clampi(line_index, 0, row_count() - 1)
	_collapse(row)
	_anchor = row
	if _finding():
		find.look_from(row)
	set_scroll_offset(row * row_height() - (size.y - row_height()) / 2.0)
	# Sideways too, when the line's first match is out of sight (a long line).
	var marks: PackedInt32Array = row_data(row).get("marks", PackedInt32Array())
	if marks.size() < 2 or _char_width <= 0.0:
		return
	_update_h_range()
	var room: float = content_width() - _lead_width() - _text_left(0)
	var from: float = marks[0] * _char_width
	var to: float = marks[1] * _char_width
	if from < _h_scroll.value or to > _h_scroll.value + room:
		_h_scroll.value = maxf(0.0, from - room / 3.0)


## Whether line `line_index` (0-based) is on screen.
func shows_line(line_index: int) -> bool:
	var top: float = line_index * row_height()
	return top >= scroll_offset() and top + row_height() <= scroll_offset() + size.y


func _draw_text(data: Dictionary, kind: int, row: int, side: int, left: float, rect: Rect2, baseline: float,
		bg: Color) -> void:
	var inserted: PackedInt32Array = data.get("inserted", PackedInt32Array())
	var marks: PackedInt32Array = data.get("marks", PackedInt32Array())
	if inserted.is_empty() and not _replacing(data):
		if _finding() and not marks.is_empty():
			data = data.duplicate()
			data["marks"] = PackedInt32Array()
		super(data, kind, row, side, left, rect, baseline, bg)
		return
	# The matches and their replacements tinted here, under the text; the
	# view's own match tint left out.
	var skip: int = int(_h_scroll.value / _char_width) if _char_width > 0.0 else 0
	var column_x: Callable = func(column: int) -> float: return left + (column - skip) * _char_width
	var middle: float = roundf(baseline - _font.get_ascent(_font_size) * 0.3) + 0.5
	for pair: Array in [[marks, &"replace_old_bg"], [inserted, &"replace_new_bg"]]:
		var ranges: PackedInt32Array = pair[0]
		var color: Color = get_theme_color(pair[1], SearchResultsList.RESULTS_THEME_TYPE)
		for i: int in range(_first_range(ranges, skip), ranges.size() - 1, 2):
			if column_x.call(ranges[i]) >= rect.end.x:
				break
			var from: float = maxf(column_x.call(ranges[i]), left)
			var to: float = minf(column_x.call(ranges[i + 1]), rect.end.x)
			if to > from:
				draw_rect(Rect2(from, rect.position.y, to - from, rect.size.y), color)
	var shown: Dictionary = data.duplicate()
	shown["marks"] = PackedInt32Array()
	super(shown, kind, row, side, left, rect, baseline, bg)
	var strike: Color = get_theme_color(&"strike_color", SearchResultsList.RESULTS_THEME_TYPE)
	for i: int in range(_first_range(marks, skip), marks.size() - 1, 2):
		if column_x.call(marks[i]) >= rect.end.x:
			break
		var from: float = maxf(column_x.call(marks[i]), left)
		var to: float = minf(column_x.call(marks[i + 1]), rect.end.x)
		if to > from:
			draw_line(Vector2(from, middle), Vector2(to, middle), strike, 1.0)


func _replacing(data: Dictionary) -> bool:
	return replacing and not (data.get("marks", PackedInt32Array()) as PackedInt32Array).is_empty()
