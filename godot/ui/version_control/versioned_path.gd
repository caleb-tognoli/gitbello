class_name VersionedPath
extends Container
## A preview's file path with its `VersionChip` right after it. When both do
## not fit, the chip keeps up to `CHIP_SHARE` of the row and the path is cut
## to the rest. Never wider than its parent gives it.

## The share of a narrow row the chip may keep.
const CHIP_SHARE: float = 0.45

var path: PathLabel = PathLabel.new()
var chip: VersionChip = VersionChip.new()


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_PASS
	add_child(path)
	add_child(chip)


func _notification(what: int) -> void:
	if what == NOTIFICATION_SORT_CHILDREN:
		_place()
	elif what == NOTIFICATION_THEME_CHANGED:
		update_minimum_size()


func _get_minimum_size() -> Vector2:
	# The chip's height counts while it is hidden: the bar never jumps.
	return Vector2(0.0, maxf(path.get_combined_minimum_size().y, chip.get_combined_minimum_size().y))


## Marks the path with `mark` drawn at `mark_size` (null: none).
func show_mark(mark: Texture2D, mark_size: Vector2) -> void:
	path.mark_size = mark_size
	path.mark = mark
	queue_sort()


## Shows `value` as the path.
func show_path(value: String) -> void:
	path.path = value
	queue_sort()


func _place() -> void:
	if not chip.visible:
		fit_child_in_rect(path, Rect2(Vector2.ZERO, size))
		return
	var gap: float = float(get_theme_constant(&"separation", &"HeaderRow"))
	var room: float = maxf(size.x - gap, 0.0)
	var wanted: float = ceilf(path.full_width() + path.mark_room()) + 1.0
	var chip_width: float = minf(chip.full_width(), maxf(room - wanted, room * CHIP_SHARE))
	var path_width: float = minf(wanted, room - chip_width)
	fit_child_in_rect(path, Rect2(0.0, 0.0, path_width, size.y))
	var height: float = chip.get_combined_minimum_size().y
	fit_child_in_rect(chip, Rect2(path_width + gap, floorf((size.y - height) * 0.5), chip_width, height))
