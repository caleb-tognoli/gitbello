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

## Whether rows show replacements (the replace row is open), so a line whose
## matches are all replaced by "" still shows them struck through.
var replacing: bool = false


func _init() -> void:
	super()
	number_columns = 1
	reveals_selection = false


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
