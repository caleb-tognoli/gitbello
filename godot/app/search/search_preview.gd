class_name SearchPreview
extends DiffView
## The file of Search's selected match, as the searched source has it
## (`RepoSession.repo_search_preview_lines`): the diff view's unchanged lines
## with one number column, every match tinted and the selected match's line
## more strongly (`marks`, `current`). Read-only; text selects and copies as
## in any diff.


func _init() -> void:
	super()
	number_columns = 1
	reveals_selection = false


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
