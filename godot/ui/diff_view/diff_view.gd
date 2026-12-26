class_name DiffView
extends VirtualList
## A file diff drawn in a monospace font, unified or side by side, with
## syntax colors and the changed words of paired lines highlighted.
##
## Unified rows come from `source.call(start, count, columns)`: lines like
## `{index, kind, old, new, text, no_newline, hl, syntax}` (kind 0 = hunk
## header, 1 = context, 2 = added, 3 = removed; `hl` = changed `[start, end)`;
## `syntax` = `start, end, token` triples; `marks` = search matches as
## `[start, end)` pairs, tinted, more strongly on a `current` line; `found` =
## the find bar's matches (`DiffFind`), tinted, `find_current` more strongly;
## `index` -1 for an unchanged line
## outside the hunks; kind 5 = a marker row, `marker` `no_newline`,
## `line_endings` with `from`, `to` and `lines`, `bom` with `change` or
## `encoding` with `from` and `to`). Side-by-side rows come from
## `split_source.call(start, count, columns)` as `{left, right}` lines (or
## {}). Only a window around the visible rows is fetched.
##
## A line too long to go whole gives its `width` in columns, and `text` holds
## the part in `columns` (a `Vector2i`: from, up to), which starts at column
## `at`; `syntax` and `found` hold what touches that part. Every column counts
## from the line's start. The rows are read with the columns on screen and a
## margin, and again once a sideways scroll leaves them; what needs other
## columns (copying, words) reads them with `text_range`.
##
## The text is selected like plain text: drag, double-click a word (drag on
## by words), triple-click a line (drag on by lines), Shift+click to extend,
## Shift+Left/Right (with Ctrl, by words), Ctrl+A, Ctrl+C; side by side, on
## one side at a time. The arrow keys move a line at a time (Shift extends)
## and show a caret. `selected_or_cursor()` gives the lines the selection
## touches. A header row with `expand` (`up`, `down`, `both`, `all`) draws
## buttons for its `gap` that emit `expand_requested`, and says how many
## lines the gap hides (`hidden`); the end row is one button.
## With `pickable`, a gutter of commit checkboxes comes first, from each
## line's `picked` (`all`, `none`, `partial`, or empty for no box); clicking
## one emits `pick_clicked`. With a `group_label` (commit groups) the boxes
## are number buttons (`PickPainter.draw_group`) and emit the same.
## Conflicted files (the resolver) use the same rows: ours as removed lines,
## theirs as added ones, the base as kind 4, and a header per conflict block
## (`block` >= 0) with buttons that emit `block_action`. Their `side` (`ours`,
## `theirs`, `base`) draws them in the sides' own colours, with a bar at the
## gutter's edge instead of a +/− mark.
## With an `editor` (Changes' working copy), a click on the file's lines
## puts a text caret there and keys edit the file (see `DiffEditing`).
## With `changes` (the Files view), marks at the gutter's edge show what the
## file changed since the last commit, and one change can be open: a row of
## kind 6 with its buttons, then its old lines (see `DiffChanges`).
## With minimap sources (`set_minimap_sources`), a `DiffMinimap` replaces the
## vertical scroll bar. With a `change_source`, `jump_to_change` steps through
## the change blocks; jumps ease (`ease_to_offset`) and any input finishes
## them. With `enable_find`, Ctrl+F opens a find bar over the rows.

## A checkbox was clicked: the line indices of its row, and whether to pick
## them (the box was not `all`).
signal pick_clicked(lines: PackedInt32Array, include: bool)
## An expander was clicked: show more of gap `gap` (`up`, `down` or `all`).
signal expand_requested(gap: int, how: String)
## A conflict block's button was clicked: `ours`, `theirs` or `both`.
signal block_action(block: int, action: String)
## The Undo beside lines that a block choice just wrote was clicked.
signal undo_choice_requested()
## With `crosses_edges`, Up on the first row (`forward` false) or Down on
## the last one asked to go on into the neighbouring card.
signal edge_crossed(forward: bool)
## The sideways bar showed or hid (the lines got wider or narrower than the view).
signal sideways_bar_toggled(shown: bool)
## The rows were read again (`show_lines`; `keep`: the same file).
signal lines_shown(keep: bool)

const DIFF_THEME_TYPE: StringName = &"DiffView"
const FETCH_MARGIN: int = 128
## Columns read on each side of those on screen (of lines too long to go whole).
const COLUMN_MARGIN: int = 1000
## How far a name reaches from the column it is looked up at.
const NAME_REACH: int = 1000
const KIND_HUNK: int = 0
const KIND_CONTEXT: int = 1
const KIND_ADDED: int = 2
const KIND_REMOVED: int = 3
## The base of a conflict block (between ours and theirs).
const KIND_BASE: int = 4
## A note between lines: no newline at the end of the file, or (after the
## last line) line endings changed. Not text: never selected or copied.
const KIND_MARKER: int = 5
## The row of an open change's buttons (`DiffChanges`). Not text either.
const KIND_BAR: int = 6
const TEXTLESS_KINDS: PackedInt32Array = [KIND_HUNK, KIND_MARKER, KIND_BAR]
## Marker rows that span both sides side by side (a no-newline row shows on
## its side only).
const SPANNING_MARKERS: PackedStringArray = ["line_endings", "bom", "encoding"]
## A conflict header's buttons: what each keeps (`%s` is the side's name)
## and the action whose shortcut its tooltip names.
const BLOCK_TIPS: Dictionary[String, String] = {
	"ours": "Keep the lines of %s (ours)",
	"theirs": "Keep the lines of %s (theirs)",
	"both": "Keep both, in either order",
}
const BLOCK_ACTIONS: Dictionary[String, StringName] = {
	"ours": &"conflict.use_ours", "theirs": &"conflict.use_theirs", "both": &"conflict.use_both",
}
## The arrows of the side-by-side block buttons, pointing at their side.
const SPLIT_ARROWS: PackedStringArray = ["◀  ", "  ▶"]
## How long the lines a block choice wrote stay highlighted, and how long
## their Undo shows (ms).
const FLASH_MSEC: int = 1200
const CHOICE_UNDO_MSEC: int = 6000
## Longest side name a block button shows before it is shortened with "…"
## (a picked commit's name, `Revert “…”` included, fits).
const BLOCK_NAME_CHARS: int = 24
## The buttons of each `expand` value, left to right.
const EXPANDERS: Dictionary[String, Array] = {
	"up": ["up"], "down": ["down"], "both": ["down", "up"], "all": ["all"],
}
const EXPANDER_ICONS: Dictionary[String, StringName] = {
	"up": &"ExpandUp", "down": &"ExpandDown", "all": &"ExpandAll",
}
const EXPANDER_TIPS: Dictionary[String, String] = {
	"up": "More lines above",
	"down": "More lines below",
	"all": "All hidden lines",
}
## Width of the bar that marks a conflict side's lines in the gutter.
const CONFLICT_BAR_WIDTH: float = 3.0
## Expander buttons are this many rows wide.
const EXPANDER_WIDTH: float = 1.6
## What a drag extends by after the click that started it.
enum Unit { CHAR, WORD, LINE }
## Clicks this close in time (ms) and space (px) count as one double or
## triple click.
const MULTI_CLICK_MSEC: int = 450
const MULTI_CLICK_DISTANCE: float = 6.0
## Drag-scrolling speed per pixel the mouse is past the edge, per second.
const DRAG_SCROLL_RATE: float = 12.0
## Syntax kinds (and their children) whose words are no names to look up.
const NAMELESS_KINDS: PackedStringArray = ["keyword", "string", "string.escape", "number", "comment", "operator"]

## Unified lines of a range; see the class docs.
var source: Callable = Callable()
## Side-by-side rows of a range; see the class docs.
var split_source: Callable = Callable()
## `(split, from_row, forward) -> int`: the first row of the next change
## block after `from_row`, or before it, wrapping; -1 without changes
## (`RepoSession.diff_change_row`).
var change_source: Callable = Callable()
## Runs a jump within the diff or from its path, so that Back returns from it
## (set by the app).
static var jump_runner: Callable = Callable()
## `(split, row, side) -> Dictionary`: where a moved line's other end is,
## `{row, first, last}`, or empty (`RepoSession.diff_moved_target`).
var moved_source: Callable = Callable()
## Show the old and new sides next to each other.
var side_by_side: bool = false:
	set = set_side_by_side
## Names of the two sides of a conflict (ours, theirs), such as the branches,
## for the block buttons ("Use main").
var side_names: PackedStringArray = PackedStringArray(["ours", "theirs"]):
	set(value):
		side_names = value
		queue_redraw()
		_update_h_range()
## Conflict blocks in the file shown, for the headers ("Conflict 1 of 2").
var block_count: int = 0:
	set(value):
		if value != block_count:
			block_count = value
			queue_redraw()
			_update_h_range()
## Number columns of the unified layout: the old and the new line's, or one
## for a file shown as it is (blame).
var number_columns: int = 2
## Show the commit checkboxes' gutter.
var pickable: bool = false:
	set(value):
		if value != pickable:
			pickable = value
			queue_redraw()
			_update_h_range()
## With commit groups, the checkboxes' label as number buttons (the view's
## group number, `PickPainter.UNGROUPED`); "" draws checkboxes.
var group_label: String = "":
	set(value):
		if value != group_label:
			group_label = value
			queue_redraw()
## Typing edits the file's lines (see `DiffEditing`); null for a read-only
## diff.
var editor: DiffEditing = null
## The change marks of a whole file (see `DiffChanges`); null without them.
var changes: DiffChanges = null
## The find bar (`enable_find`), or null.
var find: DiffFind = null
## The find bar's current match: `(row, side, start, end)`; row -1 for none.
## Up and Down past the first and last rows emit `edge_crossed` (cards of
## `DiffStream`).
var crosses_edges: bool = false
var find_current: Vector4i = Vector4i(-1, 0, 0, 0):
	set(value):
		if value != find_current:
			find_current = value
			queue_redraw()

var _line_count: int = 0
## The rows are being read again: their selection changes are not the
## user's.
var _reloading: bool = false
var _split_count: int = 0
var _number_digits: int = 1
var _cache: Dictionary[int, Dictionary] = {}
var _h_scroll: HScrollBar = HScrollBar.new()
var _minimap: DiffMinimap = DiffMinimap.new()
var _widest: float = 0.0
## The running ease of a jump, its target and whether a step of it is
## scrolling (other scrolling cancels it).
var _ease: Tween = null
var _ease_target: float = 0.0
var _easing_step: bool = false
## The change block `jump_to_change` went to last and the offset it ended
## at; the next jump starts from it while the diff has not scrolled since.
var _change_row: int = -1
var _change_offset: float = 0.0

## Selection as `(row, column)` ends; `_sel_to` is the caret. Row -1: none.
var _sel_from: Vector2i = Vector2i(-1, 0)
var _sel_to: Vector2i = Vector2i(-1, 0)
## Side the selection is on: 0 unified or left, 1 right.
var _sel_side: int = 0
var _dragging: bool = false
var _drag_mouse: Vector2 = Vector2.ZERO
var _drag_unit: Unit = Unit.CHAR
## The word or line a double or triple click selected, which a drag keeps.
var _unit_from: Vector2i = Vector2i.ZERO
var _unit_to: Vector2i = Vector2i.ZERO
var _clicks: int = 0
var _last_click_msec: int = 0
var _last_click_at: Vector2 = Vector2.ZERO
## The caret shows after the keyboard moved it, not after the mouse.
var _keyboard_caret: bool = false
## The control that draws it, and where the rows being drawn put it.
var _caret: DiffCaret = DiffCaret.new()
var _caret_box: Rect2 = Rect2()
## `[row, how]` of the expander under the mouse, or [].
var _hover: Array = []
## `[row, action]` of the block button under the mouse, or [].
var _block_hover: Array = []
## Gap whose expander was pressed, until the rows change; -1 for none.
var _expanding_gap: int = -1
## Rows a block choice just wrote (`x` first, `y` count), what they say
## ("Used main"), how strongly they are highlighted (fading to 0) and until
## when their Undo shows; `x` -1 for none.
var _choice_rows: Vector2i = Vector2i(-1, 0)
var _choice_text: String = ""
var _choice_until: int = 0
var _choice_hover: bool = false
## The moved run's arrow under the mouse: `(row, side)`, or row -1.
var _moved_hover: Vector2i = Vector2i(-1, 0)
## `_nameless_kinds()`, once read.
static var _nameless: Dictionary[int, bool] = {}
## Whether Ctrl marks the name under the mouse and Ctrl+click looks up its
## definition (`definition.open`); off in the resolver.
var follows_names: bool = true
## A name Ctrl doesn't mark: the one whose definition this shows.
var unmarked_name: String = ""
## The name marked under the mouse while Ctrl is held (`name_at`), or empty.
var _link: Dictionary = {}
## The name the menu was opened on, until the next input.
var _pointed: Dictionary = {}
## Where the mouse is over the view, or (-1, -1).
var _mouse_at: Vector2 = Vector2(-1.0, -1.0)
var flash_strength: float = 0.0:
	set(value):
		flash_strength = value
		queue_redraw()

var _font: Font = null
var _font_size: int = 0
## The UI font, for conflict headers and their buttons.
var _ui_font: Font = null
var _ui_font_size: int = 0
var _button_box: StyleBoxFlat = StyleBoxFlat.new()
var _button_hover_box: StyleBoxFlat = StyleBoxFlat.new()
var _char_width: float = 0.0
var _padding: float = 0.0
var _colors: Dictionary[StringName, Color] = {}
## Colours by syntax token kind id (`AppTheme.syntax_colors`); transparent for
## kinds drawn as plain text.
var _syntax: PackedColorArray = PackedColorArray()
## `_syntax`, then plain text and hunk text, made readable on a background
## (`AppTheme.readable_colors`), by that background: the row's, the
## changed words' or the selection over either.
var _tables: Dictionary[Color, PackedColorArray] = {}
var _picks: PickPainter = PickPainter.new()


func _init() -> void:
	add_to_group(ThemeManager.CODE_GROUP)
	super()
	draws_selection = false
	reveals_selection = false


func _ready() -> void:
	super()
	# First, so the scroll bars and the minimap stay above it.
	add_child(_caret, false, Node.INTERNAL_MODE_FRONT)
	move_child(_caret, 0)
	add_child(_h_scroll, false, Node.INTERNAL_MODE_FRONT)
	_h_scroll.set_anchors_and_offsets_preset(Control.PRESET_BOTTOM_WIDE)
	_h_scroll.value_changed.connect(func(_v: float) -> void: queue_redraw())
	_minimap.view = self
	add_child(_minimap, false, Node.INTERNAL_MODE_FRONT)
	resized.connect(_layout_minimap)
	mouse_exited.connect(func() -> void:
		_set_hover([])
		_block_hover = []
		_mouse_at = Vector2(-1.0, -1.0)
		if changes != null:
			changes.hover(_mouse_at)
		_set_link({}))
	set_process(false)
	_update_theme()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_update_theme()
		queue_redraw()
	elif what == NOTIFICATION_FOCUS_ENTER or what == NOTIFICATION_FOCUS_EXIT:
		if what == NOTIFICATION_FOCUS_EXIT:
			# A view that hides loses the focus and does not draw again.
			_caret.clear()
		queue_redraw()
	elif what == NOTIFICATION_DRAW:
		# Scrolling, selecting and reloading all redraw the rows.
		_minimap.queue_redraw()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		if not _hover.is_empty():
			tooltip_text = tr(EXPANDER_TIPS.get(String(_hover[1]), ""))
		queue_redraw()


func _draw() -> void:
	_caret_box = Rect2()
	super()
	if changes != null:
		changes.draw_lane()
	_caret.show_at(_caret_box, _colors[&"caret_color"])


## Shows a diff of `line_count` lines (`split_count` side-by-side rows);
## `max_line_number` sizes the number gutter. Keeps the scroll position when
## `keep_scroll` (a reload of the same file), and the selection too when the
## rows are the same.
func show_lines(line_count: int, max_line_number: int, keep_scroll: bool, split_count: int = -1) -> void:
	var rows_changed: bool = line_count != _line_count \
			or (split_count if split_count >= 0 else line_count) != _split_count
	var row_before: int = cursor
	var count_before: int = row_count()
	var moved: bool = changes != null and changes.rows_replaced(keep_scroll)
	rows_changed = rows_changed or moved
	_reloading = true
	_link = {}
	_pointed = {}
	_line_count = line_count
	_split_count = split_count if split_count >= 0 else line_count
	_number_digits = maxi(1, str(max_line_number).length())
	_cache.clear()
	if rows_changed or not keep_scroll:
		_cancel_ease()
		_change_row = -1
		_expanding_gap = -1
		_choice_rows = Vector2i(-1, 0)
	if not keep_scroll:
		_widest = 0.0
		_h_scroll.value = 0.0
		set_scroll_offset(0.0)
	refresh()
	if not keep_scroll:
		_reset_selection()
	elif rows_changed:
		# Rows mean other lines now: keep only the caret's row, so Enter can
		# pick line after line.
		if moved:
			row_before = changes.moved_row(row_before, count_before)
		_collapse(mini(row_before, row_count() - 1))
	if moved and keep_scroll:
		changes.hold_place()
	_minimap.reset()
	_layout_minimap()
	_minimap.rows_shown()
	if editor != null:
		editor.rows_changed(keep_scroll)
	_reloading = false
	if find != null:
		find.rows_changed(keep_scroll)
	lines_shown.emit(keep_scroll)


## Drops the fetched rows so they are read again (their picks changed).
func invalidate() -> void:
	_cache.clear()
	_minimap.reset()
	queue_redraw()
	if editor != null:
		_reloading = true
		editor.rows_changed(true)
		_reloading = false
	if find != null:
		find.rows_changed(true)


## Adds the find bar (`DiffFind`): `session_source` gives the session and
## `slot` the rows' slot for its `find_*` calls; `available` (optional) says
## when there is text to find in.
func enable_find(session_source: Callable, slot: String, available: Callable = Callable()) -> DiffFind:
	if find == null:
		find = DiffFind.new()
		find.setup(self)
		add_child(find, false, Node.INTERNAL_MODE_FRONT)
	find.session_source = session_source
	find.slot = slot
	find.available = available
	return find


## Where the minimap gets its tiles, overview and strip positions (see
## `DiffMinimap`); the plain scroll bar shows until tiles and overview are
## set.
func set_minimap_sources(tiles: Callable, overview: Callable,
		positions: Callable = Callable(), targets: Callable = Callable()) -> void:
	_minimap.tile_source = tiles
	_minimap.overview_source = overview
	_minimap.position_source = positions
	_minimap.target_source = targets
	shows_scroll_bar = not _minimap.has_sources()
	_minimap.reset()
	_layout_minimap()


## Shows the minimap's preview, or only its strip.
func set_minimap_enabled(value: bool) -> void:
	if value != _minimap.enabled:
		_minimap.enabled = value
		_minimap.reset()
		_layout_minimap()


func minimap() -> DiffMinimap:
	return _minimap


## First and last row the selection touches, or (-1, -1) without one.
func selection_rows() -> Vector2i:
	if not has_selection():
		return Vector2i(-1, -1)
	var ends: Array[Vector2i] = _ordered()
	return Vector2i(ends[0].x, ends[1].x)


func _scroll_column_width() -> float:
	return _minimap.column_width() if _minimap.has_sources() else super()


func _layout_minimap() -> void:
	var width: float = _minimap.column_width()
	_minimap.visible = width > 0.0
	_minimap.position = Vector2(size.x - width, 0.0)
	_minimap.size = Vector2(width, size.y)
	_update_h_range()
	queue_redraw()


## The checkbox of `row`: its line's `picked`, both sides combined side by
## side (`all` or `none` when they agree, else `partial`); "" for no box.
func row_pick(row: int) -> String:
	var states: PackedStringArray = PackedStringArray()
	for data: Dictionary in _row_lines(row):
		var picked: String = String(data.get("picked", ""))
		if not picked.is_empty() and int(data.get("kind", -1)) != KIND_CONTEXT:
			states.append(picked)
	if states.is_empty():
		return ""
	for state: String in states:
		if state != states[0]:
			return "partial"
	return states[0]


## Whether every line with a checkbox among the selected rows (or the
## cursor's row) is picked.
func selection_fully_picked() -> bool:
	var rows: PackedInt32Array = selected_rows()
	if rows.is_empty() and cursor >= 0:
		rows.append(cursor)
	for row: int in rows:
		var state: String = row_pick(row)
		if not state.is_empty() and state != "all":
			return false
	return true


func set_side_by_side(value: bool) -> void:
	if value == side_by_side:
		return
	side_by_side = value
	_choice_rows = Vector2i(-1, 0)
	_cache.clear()
	set_scroll_offset(0.0)
	refresh()
	_reset_selection()
	_minimap.reset()
	_layout_minimap()
	if find != null:
		find.rows_changed(false)


## The sideways bar's height.
func sideways_bar_height() -> float:
	return _h_scroll.get_combined_minimum_size().y


## Horizontal scroll offset in pixels.
func h_scroll() -> float:
	return _h_scroll.value


## Scrolls sideways to `offset`. Lines not drawn yet count for nothing, so
## a view that was just filled takes it once it has drawn them.
func set_h_scroll(offset: float) -> void:
	_h_scroll.value = offset


func scroll_axes() -> Vector2i:
	return Vector2i(1 if _h_scroll.visible else 0, super().y)


func scroll_by(delta: Vector2) -> void:
	finish_ease()
	super(delta)
	_h_scroll.value += delta.x


func set_scroll_offset(offset: float) -> void:
	if not _easing_step and not is_equal_approx(offset, scroll_offset()):
		_cancel_ease()
	super(offset)


## Scrolls to `offset` over the theme's `ease_msec`, ease-out cubic, from
## where the diff is now (a running ease stops there).
func ease_to_offset(offset: float) -> void:
	_cancel_ease()
	if is_driven():
		reveal_host.call(offset, offset + size.y)
		return
	var target: float = clampf(offset, 0.0, max_scroll_offset())
	var seconds: float = get_theme_constant(&"ease_msec", DIFF_THEME_TYPE) / 1000.0
	if seconds <= 0.0 or not is_inside_tree() or is_equal_approx(target, scroll_offset()):
		set_scroll_offset(target)
		return
	_ease_target = target
	_ease = create_tween()
	_ease.tween_method(_ease_step, scroll_offset(), target, seconds) 			.set_trans(Tween.TRANS_CUBIC).set_ease(Tween.EASE_OUT)


func is_easing() -> bool:
	return _ease != null and _ease.is_running()


## Where scrolling ends: the ease's target while easing, else the offset.
func target_scroll_offset() -> float:
	return _ease_target if is_easing() else scroll_offset()


## Ends a running ease at its target.
func finish_ease() -> void:
	if is_easing():
		var target: float = _ease_target
		_cancel_ease()
		set_scroll_offset(target)


func _cancel_ease() -> void:
	if _ease != null:
		_ease.kill()
		_ease = null


func _ease_step(offset: float) -> void:
	_easing_step = true
	set_scroll_offset(offset)
	_easing_step = false


## Eases to the first row of the next change block (`forward`) or the
## previous one, centred, wrapping past either end. It counts from the block
## it went to last while the diff has not scrolled since, else from the
## middle row. False without changes.
func jump_to_change(forward: bool) -> bool:
	if changes != null:
		return changes.step(forward)
	if not change_source.is_valid() or row_count() == 0:
		return false
	var from: int = _change_row
	if from < 0 or not is_equal_approx(target_scroll_offset(), _change_offset):
		from = int((target_scroll_offset() + size.y / 2.0) / row_height())
	var row: int = int(change_source.call(side_by_side, from, forward))
	if row < 0 or row >= row_count():
		return false
	ease_to_offset(row * row_height() - (size.y - row_height()) / 2.0)
	_change_row = row
	_change_offset = target_scroll_offset()
	return true


## The line of `row` on `side` when it was moved (has a `moved` key), else
## an empty dictionary.
func moved_line(row: int, side: int) -> Dictionary:
	var data: Dictionary = _side_line(row, side)
	return data if data.has("moved") else {}


## The moved line the caret or selection is on: `(row, side)`, the
## selection's side first; row -1 when it is on none.
func moved_at_selection() -> Vector2i:
	var row: int = selection_caret().x if _sel_to.x >= 0 else cursor
	if row < 0 or row >= row_count():
		return Vector2i(-1, 0)
	for side: int in ([_sel_side, 1 - _sel_side] if side_by_side else [0]):
		if not moved_line(row, side).is_empty():
			return Vector2i(row, side)
	return Vector2i(-1, 0)


## Jumps from the moved line of `row` on `side` to the other end of its
## move: that end's line keeps the place on screen `row` had, and the end's
## lines are selected. False when the line was not moved.
func jump_to_moved(row: int, side: int) -> bool:
	if not moved_source.is_valid() or moved_line(row, side).is_empty():
		return false
	var target: Dictionary = moved_source.call(side_by_side, row, side)
	if target.is_empty():
		return false
	var jump: Callable = _jump_to_end.bind(target, row, side)
	if jump_runner.is_valid():
		jump_runner.call(jump)
	else:
		jump.call()
	return true


func _jump_to_end(target: Dictionary, row: int, side: int) -> void:
	var to_row: int = int(target["row"])
	var on_screen: float = row * row_height() - target_scroll_offset()
	if on_screen < 0.0 or on_screen > size.y - row_height():
		on_screen = (size.y - row_height()) / 2.0
	ease_to_offset(to_row * row_height() - on_screen)
	# The other end is on the other side side by side (removed left, added
	# right).
	_sel_side = 1 - side if side_by_side else 0
	_select_lines(int(target["first"]), int(target["last"]))
	_anchor = int(target["first"])
	if editor != null:
		editor.pointer_selected()


## The moved line under the caret or selection jumps to its other end.
func jump_to_moved_from_selection() -> bool:
	var at: Vector2i = moved_at_selection()
	return at.x >= 0 and jump_to_moved(at.x, at.y)


## "Moved to line N" (a removed end) or "Moved from line N" (an added one)
## for the moved line of `row` on `side`; empty when it was not moved.
func moved_tip(row: int, side: int) -> String:
	var data: Dictionary = moved_line(row, side)
	if data.is_empty():
		return ""
	var text: String = "Moved to line %d" if int(data.get("kind", 0)) == KIND_REMOVED else "Moved from line %d"
	return tr(text) % int(data.get("moved_line", 0))


func row_height() -> float:
	return float(maxi(1, get_theme_constant(&"row_height", DIFF_THEME_TYPE)))


## Data of a row: a line (unified) or `{left, right}` (side by side).
func row_data(row: int) -> Dictionary:
	if row < 0 or row >= row_count():
		return {}
	if not _cache.has(row):
		# A few rows at once: walks over the rows (the editor's) stay cheap.
		_fetch(row, 32)
	return _cache.get(row, {})


## The line shown on a unified row, or the new side (else old side) of a
## side-by-side row.
func line(row: int) -> Dictionary:
	var data: Dictionary = row_data(row)
	if not side_by_side:
		return data
	var right: Dictionary = data.get("right", {})
	return right if not right.is_empty() else data.get("left", {})


func line_text(row: int) -> String:
	var side: int = 1 if side_by_side and not _side_line(row, 1).is_empty() else 0
	return text_range(row, side, 0, _line_width(line(row)))


## Columns `from` up to `to` of the text `row` shows on `side`.
func text_range(row: int, side: int, from: int, to: int) -> String:
	return _part_text(_line_part(row, side, from, to), from, to)


## Line indices of the rows the selection touches (or the cursor's row),
## both sides of side-by-side rows included.
func selected_or_cursor() -> PackedInt32Array:
	var rows: PackedInt32Array = selected_rows()
	if rows.is_empty() and cursor >= 0:
		rows.append(cursor)
	var lines: PackedInt32Array = PackedInt32Array()
	for row: int in rows:
		for data: Dictionary in _row_lines(row):
			var index: int = int(data.get("index", -1))
			if index >= 0 and not lines.has(index):
				lines.append(index)
	lines.sort()
	return lines


## Whether F7 has changes to step through here.
func has_changes() -> bool:
	return changes.count() > 0 if changes != null else change_source.is_valid()


## Whether some text is selected.
func has_selection() -> bool:
	return _sel_from.x >= 0 and _sel_from != _sel_to


## Rows the selection touches; one that it only reaches at its start does
## not count.
func selected_rows() -> PackedInt32Array:
	var rows: PackedInt32Array = PackedInt32Array()
	if not has_selection():
		return rows
	var ends: Array[Vector2i] = _ordered()
	var last: int = ends[1].x - 1 if ends[1].y == 0 and ends[1].x > ends[0].x else ends[1].x
	for row: int in range(ends[0].x, mini(last, row_count() - 1) + 1):
		rows.append(row)
	return rows


func is_selected(row: int) -> bool:
	return selected_rows().has(row)


## The selected text, lines joined by newlines (hunk headers left out).
func selected_text() -> String:
	if not has_selection():
		return ""
	var ends: Array[Vector2i] = _ordered()
	var parts: PackedStringArray = PackedStringArray()
	for row: int in range(ends[0].x, mini(ends[1].x, row_count() - 1) + 1):
		var data: Dictionary = _side_line(row, _sel_side)
		if data.is_empty() or int(data.get("kind", KIND_HUNK)) in TEXTLESS_KINDS \
				or (changes != null and changes.leaves_out(row, ends[0].x, ends[1].x)):
			continue
		var from: int = ends[0].y if row == ends[0].x else 0
		var to: int = ends[1].y if row == ends[1].x else _line_width(data)
		parts.append(own_text(row, _sel_side, from, to))
	return "\n".join(parts)


## Selects the whole text of `row` and puts the caret there.
func select_only(row: int) -> void:
	_select_lines(row, row)
	_anchor = row
	if row >= 0:
		scroll_to_row(row)


## Selects the whole text of rows `from` to `to`.
func select_lines(from: int, to: int) -> void:
	_select_lines(from, to)


func clear_selection() -> void:
	_collapse(cursor)


func select_all() -> void:
	if editor != null and editor.is_active():
		editor.select_all()
	elif changes != null and row_count() > 0:
		# The file's lines, an open change's old ones left out.
		var last: int = changes.past_open(row_count() - 1, false)
		if last >= 0:
			_sel_side = 0
			_select_lines(mini(changes.past_open(0, true), last), last)
			editor.pointer_selected()
	elif row_count() > 0:
		_select_lines(0, row_count() - 1)


## The expanders of `row` (`up`, `down`, `both`, `all`, or "").
func row_expanders(row: int) -> String:
	return String(_side_line(row, 0).get("expand", ""))


## Clicks expander `how` of `row`, as the mouse would.
func press_expander(row: int, how: String) -> void:
	var data: Dictionary = _side_line(row, 0)
	if EXPANDERS.get(String(data.get("expand", "")), []).has(how):
		_expanding_gap = int(data.get("gap", -1))
		queue_redraw()
		expand_requested.emit(_expanding_gap, how)


## Opens every line of gap `gap` (as its expanders would).
func expand_gap(gap: int) -> void:
	_expanding_gap = gap
	queue_redraw()
	expand_requested.emit(gap, "all")


## What `row`'s expanders say: the lines its gap hides, or that they load.
func expander_label(row: int) -> String:
	var data: Dictionary = _side_line(row, 0)
	if String(data.get("expand", "")).is_empty():
		return ""
	if int(data.get("gap", -1)) == _expanding_gap:
		return tr("Loading…")
	var hidden_count: int = int(data.get("hidden", -1))
	if String(data.get("text", "")).is_empty():
		if hidden_count <= 0:
			return tr("Show more lines")
		return tr("Show %d more line") % hidden_count if hidden_count == 1 else tr("Show %d more lines") % hidden_count
	if hidden_count <= 0:
		return ""
	return tr("1 line hidden") if hidden_count == 1 else tr("%d lines hidden") % hidden_count



## The conflict block a row belongs to (its header, a side or the base), or -1.
func row_block(row: int) -> int:
	for data: Dictionary in _row_lines(row):
		var block: int = int(data.get("block", -1))
		if block >= 0:
			return block
	return -1


## The header row of the next (or previous) conflict block from `from`,
## wrapping around; only block `block` when it is >= 0. -1 when none.
func find_block_header(from: int, forward: bool, block: int = -1) -> int:
	var count: int = row_count()
	for step: int in range(1, count + 1):
		var row: int = posmod(from + (step if forward else -step), count)
		var data: Dictionary = _side_line(row, 0)
		var found: int = int(data.get("block", -1))
		if int(data.get("kind", -1)) == KIND_HUNK and found >= 0 and (block < 0 or found == block):
			return row
	return -1


## Where button `action` of the conflict header on `row` is, in this
## control's coordinates (empty when the row is not a header).
func block_button_rect(row: int, action: String) -> Rect2:
	var data: Dictionary = _side_line(row, 0)
	if int(data.get("block", -1)) < 0 or int(data.get("kind", -1)) != KIND_HUNK:
		return Rect2()
	var top: float = row * row_height() - scroll_offset()
	var rect: Rect2 = Rect2(_lead_width(), top, content_width() - _lead_width(), row_height())
	for entry: Array in _block_rects(rect):
		if String(entry[0]) == action:
			return entry[1]
	return Rect2()


## Lines of block `block` on each side (`x` ours, `y` theirs).
func block_side_lines(block: int) -> Vector2i:
	var header: int = find_block_header(-1, true, block)
	var lines: Vector2i = Vector2i.ZERO
	if header < 0:
		return lines
	for row: int in range(header + 1, row_count()):
		if row_block(row) != block:
			break
		for data: Dictionary in _row_lines(row):
			match String(data.get("side", "")):
				"ours":
					lines.x += 1
				"theirs":
					lines.y += 1
	return lines


## Highlights `count` rows from `first` (what a block choice wrote, saying
## `text`) for a moment, with an Undo beside them for a few seconds.
func show_choice(first: int, count: int, text: String) -> void:
	_choice_rows = Vector2i(first, maxi(1, count))
	_choice_text = text
	_choice_until = Time.get_ticks_msec() + CHOICE_UNDO_MSEC
	flash_strength = 1.0
	create_tween().tween_property(self, "flash_strength", 0.0, FLASH_MSEC / 1000.0) \
			.set_ease(Tween.EASE_IN).set_trans(Tween.TRANS_QUAD)
	get_tree().create_timer(CHOICE_UNDO_MSEC / 1000.0).timeout.connect(queue_redraw)


## Drops the Undo of the last block choice.
func clear_choice() -> void:
	_choice_rows = Vector2i(-1, 0)
	_choice_hover = false
	queue_redraw()


## Whether the Undo of the last block choice shows (for tests).
func choice_undo_shown() -> bool:
	return _choice_rows.x >= 0 and _choice_rows.x < row_count() and Time.get_ticks_msec() < _choice_until


## Where the choice's Undo button is, in this control's coordinates (empty
## when it does not show).
func choice_undo_rect() -> Rect2:
	if not choice_undo_shown():
		return Rect2()
	var label: String = tr("Undo")
	var width: float = _ui_font.get_string_size(label, HORIZONTAL_ALIGNMENT_LEFT, -1, _ui_font_size).x \
			+ _icon_side() + _padding * 2.5
	var top: float = _choice_rows.x * row_height() - scroll_offset()
	return Rect2(content_width() - width - _padding * 0.5, top + 1.0, width, row_height() - 2.0)


## Clicks a conflict header's button, as the mouse would.
func press_block(row: int, action: String) -> void:
	var data: Dictionary = _side_line(row, 0)
	if int(data.get("block", -1)) >= 0 and int(data.get("kind", -1)) == KIND_HUNK:
		block_action.emit(int(data["block"]), action)


## Whether there is text to copy: a selection, or an open change's old lines
## under the caret.
func can_copy() -> bool:
	return has_selection() or (changes != null and changes.on_old_lines())


## Copies the selected text (while editing, the file's text: the caret's
## line without a selection; on an open change's old lines without one, all
## of them); false when nothing is selected.
func copy_selection() -> bool:
	if editor != null and editor.is_active():
		return editor.copy()
	if not has_selection():
		if can_copy():
			DiffEditing.clipboard_set.call(changes.old_text())
			return true
		return false
	DisplayServer.clipboard_set(selected_text())
	return true


## Whether the caret is drawn (after keyboard moves, or while editing).
func caret_shown() -> bool:
	return _keyboard_caret and has_focus() and _sel_to.x >= 0


## Whether the caret blinks now (a timer runs only then).
func caret_blinks() -> bool:
	return _caret.is_blinking()


## The word (letters, digits and `_`, as Find's Whole word) the drawn caret
## is in or just after, with nothing selected; "" otherwise.
func word_at_caret() -> String:
	if has_selection() or not caret_shown():
		return ""
	var before: String = own_text(_sel_to.x, _sel_side, maxi(0, _sel_to.y - NAME_REACH), _sel_to.y)
	var text: String = before + own_text(_sel_to.x, _sel_side, _sel_to.y, _sel_to.y + NAME_REACH)
	var column: int = before.length()
	var start: int = column
	while start > 0 and _char_class(text[start - 1]) == 0:
		start -= 1
	var end: int = column
	while end < text.length() and _char_class(text[end]) == 0:
		end += 1
	return text.substr(start, end - start)


## The name at column `column` of `row`'s text on `side`: `{row, side, start,
## end, name}`, or empty where there is none (a keyword, a number, text in a
## string or a comment).
func name_at(row: int, side: int, column: int) -> Dictionary:
	if not follows_names or column < 0 or column >= _line_length(row, side) \
			or (changes != null and changes.is_extra(row)):
		return {}
	var data: Dictionary = _line_part(row, side, maxi(0, column - NAME_REACH), column + NAME_REACH)
	# Columns of the line, `at` before those of `text`.
	var at: int = int(data.get("at", 0))
	var text: String = String(data["text"])
	var past: int = at + text.length()
	if _char_class(text[column - at]) != 0:
		return {}
	var start: int = column
	while start > at and _char_class(text[start - at - 1]) == 0:
		start -= 1
	var end: int = column + 1
	while end < past and _char_class(text[end - at]) == 0:
		end += 1
	var syntax: PackedInt32Array = data.get("syntax", PackedInt32Array())
	for i: int in range(0, syntax.size() - 2, 3):
		if column < syntax[i] or column >= syntax[i + 1]:
			continue
		if _nameless_kinds().has(syntax[i + 2]):
			return {}
		# PowerShell's `Get-Item` is one word of its syntax.
		var token: String = text.substr(syntax[i] - at, syntax[i + 1] - syntax[i]) \
				if syntax[i] >= at and syntax[i + 1] <= past else ""
		if token.contains("-") and token.replace("-", "_").is_valid_ascii_identifier():
			start = syntax[i]
			end = syntax[i + 1]
		break
	if text[start - at].is_valid_int():
		return {}
	return {"row": row, "side": side, "start": start, "end": end, "name": text.substr(start - at, end - start)}


## Puts the caret, drawn, at the start of the name `word` in `row`; false
## when the row has none.
func put_caret_on(row: int, word: String) -> bool:
	if word.is_empty():
		return false
	var text: String = text_range(row, 0, 0, _line_width(side_line(row, 0)))
	var at: int = text.find(word)
	while at >= 0:
		if String(name_at(row, 0, at).get("name", "")) == word:
			set_text_selection(Vector2i(row, at), Vector2i(row, at), false)
			_scroll_to_column(at)
			return true
		at = text.find(word, at + 1)
	return false


## The name the menu was opened on, else the one the caret is in or just
## after, or a selection starts in (`name_at`); empty without one.
func caret_name() -> Dictionary:
	if not _pointed.is_empty():
		return _pointed
	if _sel_to.x < 0 or _sel_to.x >= row_count():
		return {}
	var at: Vector2i = _ordered()[0] if has_selection() else _sel_to
	var found: Dictionary = name_at(at.x, _sel_side, at.y)
	if found.is_empty() and not has_selection():
		found = name_at(at.x, _sel_side, at.y - 1)
	return found


## The name marked under the mouse while Ctrl is held (`name_at`), or empty.
func marked_name() -> Dictionary:
	return _link


## The middle of column `column` of `row`'s text on `side`, in the view.
func text_position(row: int, column: int, side: int = 0) -> Vector2:
	return Vector2(_text_left(side) + (column + 0.5) * _char_width - _h_scroll.value,
			row_top(row) - scroll_offset() + row_height() / 2.0)


## The line `row` shows on `side`, or empty.
func side_line(row: int, side: int) -> Dictionary:
	return _side_line(row, side) if row >= 0 and row < row_count() else {}


## The syntax kinds whose words name nothing.
static func _nameless_kinds() -> Dictionary[int, bool]:
	if _nameless.is_empty():
		var kinds: Array[Dictionary] = RepoSession.syntax_kinds()
		for i: int in kinds.size():
			if String(kinds[i]["name"]) in NAMELESS_KINDS or String(kinds[i]["parent"]) in NAMELESS_KINDS:
				_nameless[i] = true
	return _nameless


## The name under `at`, or empty.
func _name_under(at: Vector2) -> Dictionary:
	if not follows_names or at.x < 0.0 or _char_width <= 0.0:
		return {}
	var row: int = row_at(at)
	var side: int = _side_at(at.x)
	var left: float = _text_left(side)
	if row < 0 or at.x < left:
		return {}
	return name_at(row, side, floori((at.x - left) / _char_width) + int(_h_scroll.value / _char_width))


## The name under `at` that Ctrl marks and a Ctrl+click follows, or empty.
func _link_under(at: Vector2) -> Dictionary:
	var found: Dictionary = _name_under(at)
	return found if found.get("name", "") != unmarked_name else {}


func _set_link(found: Dictionary) -> void:
	if found != _link:
		_link = found
		queue_redraw()


## Whether a text caret is on the file's lines, so keys edit them.
func is_editing() -> bool:
	return editor != null and editor.is_active()


## The side the file's lines are edited on: the right side by side.
func edit_side() -> int:
	return 1 if side_by_side else 0


## The 0-based line of the file (the new side) that `row` shows on the side
## edited, or -1 (removed lines, headers, markers, an empty side, and in the
## resolver a conflict block's lines).
func editable_line(row: int) -> int:
	var data: Dictionary = _side_line(row, edit_side())
	if data.is_empty() or int(data.get("kind", KIND_HUNK)) not in [KIND_CONTEXT, KIND_ADDED] \
			or int(data.get("block", -1)) >= 0:
		return -1
	return int(data.get("new", 0)) - 1


## The column of `row`'s text that column `column` of the file's line it
## shows is drawn at: the same, unless the row shows text that is not the
## file's (Search's replacements: `SearchPreview`).
func text_column(_row: int, column: int) -> int:
	return column


## The file's column that column `column` of `row`'s text stands for (one
## in text that is not the file's: where that text starts).
func file_column(_row: int, column: int) -> int:
	return column


## `text_range` without text that is not the file's (`text_column`).
func own_text(row: int, side: int, from: int, to: int) -> String:
	return text_range(row, side, from, to)


## Width of what sits at the right edge beside the text: the minimap, or the
## scroll bar.
func edge_width() -> float:
	return _scroll_column_width()


## The gap a header or end row opens, or -1.
func row_gap(row: int) -> int:
	return int(_side_line(row, 0).get("gap", -1))


## Whether the rows are being read again (`show_lines`, `invalidate`).
func is_reloading() -> bool:
	return _reloading


## The side of the selection, its caret end and its other end, as
## `(row, column)`.
func selection_side() -> int:
	return _sel_side


func selection_caret() -> Vector2i:
	return _sel_to


func selection_anchor() -> Vector2i:
	return _sel_from


## Selects from `from` to `to` (the caret, drawn) on the edited side (or
## `side`, 0 or 1), as `(row, column)`; with `scroll`, scrolls the caret
## into view.
func set_text_selection(from: Vector2i, to: Vector2i, scroll: bool, side: int = -1) -> void:
	var count: int = row_count()
	if count == 0:
		return
	_sel_side = edit_side() if side < 0 or not side_by_side else side
	from.x = clampi(from.x, 0, count - 1)
	to.x = clampi(to.x, 0, count - 1)
	_sel_from = Vector2i(from.x, clampi(from.y, 0, _line_length(from.x, _sel_side)))
	_sel_to = Vector2i(to.x, clampi(to.y, 0, _line_length(to.x, _sel_side)))
	cursor = to.x
	_anchor = to.x
	_keyboard_caret = true
	_caret.restart()
	if scroll:
		scroll_to_row(to.x)
		_scroll_to_column(_sel_to.y)
	queue_redraw()
	selection_changed.emit()


## Draws the caret at `column` of its row (the click's column, snapped out
## of a tab), the selection's other end kept.
func place_caret(column: int) -> void:
	var collapsed: bool = _sel_from == _sel_to
	_sel_to.y = clampi(column, 0, _line_length(_sel_to.x, _sel_side))
	if collapsed:
		_sel_from = _sel_to
	_keyboard_caret = true
	_caret.restart()
	queue_redraw()


## Scrolls to columns `start..end` of `row`'s `side`: the row eased to the
## middle when it is not in view, sideways when the columns are not.
func reveal_text(row: int, side: int, start: int, end: int) -> void:
	if row < 0 or row >= row_count():
		return
	var top: float = row * row_height()
	var shown: float = target_scroll_offset()
	# The rows under an open find bar do not count as shown.
	var covered: float = find.position.y + find.size.y if find != null and find.is_open() else 0.0
	if top < shown + covered or top + row_height() > shown + size.y:
		ease_to_offset(top - (size.y - row_height()) / 2.0)
	if _char_width <= 0.0:
		return
	var on: int = side if side_by_side else 0
	var span: Vector2 = _side_span(on)
	var visible_width: float = span.x + span.y - _text_left(on) - _char_width * 2.0
	var from: float = start * _char_width
	var to: float = end * _char_width
	if from < _h_scroll.value or to > _h_scroll.value + visible_width:
		_h_scroll.value = maxf(0.0, from - visible_width / 3.0)


## Scrolls sideways so `column` of the selected side shows.
func _scroll_to_column(column: int) -> void:
	if _char_width <= 0.0:
		return
	var span: Vector2 = _side_span(_sel_side)
	var visible_width: float = span.x + span.y - _text_left(_sel_side) - _char_width * 2.0
	var x: float = column * _char_width
	if x < _h_scroll.value:
		_h_scroll.value = maxf(0.0, x - _char_width * 4.0)
	elif x > _h_scroll.value + visible_width:
		_h_scroll.value = x - visible_width + _char_width * 4.0


# --- Selection ----------------------------------------------------------------


## `[start, end]` of the selection in reading order.
func _ordered() -> Array[Vector2i]:
	var forward: bool = _sel_from.x < _sel_to.x or (_sel_from.x == _sel_to.x and _sel_from.y <= _sel_to.y)
	if forward:
		return [_sel_from, _sel_to]
	return [_sel_to, _sel_from]


## The line on `side` of `row` (the row itself in the unified layout).
func _side_line(row: int, side: int) -> Dictionary:
	var data: Dictionary = row_data(row)
	if not side_by_side or data.is_empty():
		return data
	return data.get("right" if side == 1 else "left", {})


## Characters of `row`'s text (its left side's side by side).
func row_length(row: int) -> int:
	return _line_length(row, 0)


## Characters of `row`'s text on `side` (0 for headers and empty sides).
func _line_length(row: int, side: int) -> int:
	var data: Dictionary = _side_line(row, side)
	if data.is_empty() or int(data.get("kind", KIND_HUNK)) in TEXTLESS_KINDS:
		return 0
	return _line_width(data)


## The columns of a line's whole text.
static func _line_width(data: Dictionary) -> int:
	return int(data["width"]) if data.has("width") else String(data.get("text", "")).length()


## Whether `data`'s text holds columns `from` up to `to` of its line.
static func _holds(data: Dictionary, from: int, to: int) -> bool:
	if not data.has("width"):
		return true
	var at: int = int(data["at"])
	return at <= maxi(from, 0) and at + String(data["text"]).length() >= mini(to, int(data["width"]))


## Columns `from` up to `to` of a line whose text holds them.
static func _part_text(data: Dictionary, from: int, to: int) -> String:
	return String(data.get("text", "")).substr(from - int(data.get("at", 0)), maxi(0, to - from))


## The line `row` shows on `side`, its text holding columns `from` up to
## `to`: as fetched, or read again for them.
func _line_part(row: int, side: int, from: int, to: int) -> Dictionary:
	var data: Dictionary = _side_line(row, side)
	if _holds(data, from, to):
		return data
	var rows: Array = (split_source if side_by_side else source).call(row, 1, Vector2i(from, to))
	if rows.is_empty():
		return data
	var read: Dictionary = rows[0]
	return read.get("right" if side == 1 else "left", {}) if side_by_side else read


## Where the run of characters of class `kind` (`_char_class`) going right
## (`forward`) or left from `column` of `row`'s text on `side` ends.
func _run_end(row: int, side: int, column: int, kind: int, forward: bool) -> int:
	var length: int = _line_length(row, side)
	var step: int = 64
	while true:
		var from: int = column if forward else maxi(0, column - step)
		var chunk: String = text_range(row, side, from, mini(length, column + step) if forward else column)
		var count: int = chunk.length()
		for i: int in count:
			if _char_class(chunk[i if forward else count - 1 - i]) != kind:
				return column + (i if forward else -i)
		column += count if forward else -count
		if count < step:
			break
		step = mini(step * 8, 1 << 16)
	return column


## Selects rows `from` to `to` whole (in that direction: the caret ends on
## `to`), on the side already chosen.
func _select_lines(from: int, to: int) -> void:
	if from < 0 or to < 0 or row_count() == 0:
		_reset_selection()
		return
	from = clampi(from, 0, row_count() - 1)
	to = clampi(to, 0, row_count() - 1)
	if from <= to:
		_sel_from = Vector2i(from, 0)
		_sel_to = Vector2i(to, _line_length(to, _sel_side))
	else:
		_sel_from = Vector2i(from, _line_length(from, _sel_side))
		_sel_to = Vector2i(to, 0)
	cursor = to
	queue_redraw()
	selection_changed.emit()


## No selection: the caret alone at the start of `row` (none for -1).
func _collapse(row: int) -> void:
	_sel_to = Vector2i(row, 0) if row >= 0 else Vector2i(-1, 0)
	_sel_from = _sel_to
	cursor = row
	queue_redraw()
	selection_changed.emit()


func _reset_selection() -> void:
	_dragging = false
	_sel_side = 0
	_collapse(-1)


## `[start, end]` of the word (or run of spaces, or single other character)
## at `at`; both at `at` on an empty line.
func _word_at(at: Vector2i) -> Array[Vector2i]:
	var length: int = _line_length(at.x, _sel_side)
	if length == 0:
		return [Vector2i(at.x, 0), Vector2i(at.x, 0)]
	var column: int = clampi(at.y, 0, length - 1)
	var kind: int = _char_class(text_range(at.x, _sel_side, column, column + 1))
	if kind == 2:
		return [Vector2i(at.x, column), Vector2i(at.x, column + 1)]
	return [Vector2i(at.x, _run_end(at.x, _sel_side, column, kind, false)),
			Vector2i(at.x, _run_end(at.x, _sel_side, column, kind, true))]


## Selects from `from` to `to` (the caret).
func _select_span(from: Vector2i, to: Vector2i) -> void:
	if changes != null and from != to:
		to = changes.clamped(from, to)
	_sel_from = from
	_sel_to = to
	cursor = to.x
	queue_redraw()
	selection_changed.emit()


## The caret moved one character (or with `by_word`, one word) left or right
## of `at`, across line ends.
func _step(at: Vector2i, forward: bool, by_word: bool) -> Vector2i:
	var length: int = _line_length(at.x, _sel_side)
	var column: int = mini(at.y, length)
	if forward and column >= length:
		return Vector2i(at.x + 1, 0) if at.x + 1 < row_count() else at
	if not forward and column <= 0:
		return Vector2i(at.x - 1, _line_length(at.x - 1, _sel_side)) if at.x > 0 else at
	var one: int = 1 if forward else -1
	if not by_word:
		return Vector2i(at.x, column + one)
	column = _run_end(at.x, _sel_side, column, 1, forward)
	if column == (length if forward else 0):
		return Vector2i(at.x, column)
	var kind: int = _char_class(text_range(at.x, _sel_side, mini(column, column + one), maxi(column, column + one)))
	if kind == 2:
		return Vector2i(at.x, column + one)
	return Vector2i(at.x, _run_end(at.x, _sel_side, column, kind, forward))


## 0 = word character, 1 = space, 2 = anything else.
static func _char_class(c: String) -> int:
	if c == " ":
		return 1
	if c == "_" or c.is_valid_int() or c.is_valid_unicode_identifier():
		return 0
	return 2


## Selected columns `[from, to)` of `row` on `side`, `to` one past the text
## when the selection goes on to the next row; (-1, -1) when none.
func _selected_columns(row: int, side: int, length: int) -> Vector2i:
	if not has_selection() or side != _sel_side:
		return Vector2i(-1, -1)
	var ends: Array[Vector2i] = _ordered()
	if row < ends[0].x or row > ends[1].x or (changes != null and changes.leaves_out(row, ends[0].x, ends[1].x)):
		return Vector2i(-1, -1)
	var from: int = ends[0].y if row == ends[0].x else 0
	var to: int = ends[1].y if row == ends[1].x else length + 1
	return Vector2i(from, to) if to > from else Vector2i(-1, -1)


# --- Geometry -------------------------------------------------------------------


## Width of the gutter before the line numbers: the checkboxes' when
## `pickable`, else none. A subclass with its own gutter says how wide it is
## and draws it (`_draw_lead`, `_lead_pressed`, `_lead_hot`).
func _lead_width() -> float:
	if changes != null:
		return changes.lead_width()
	return _picks.size + _padding if pickable else 0.0


## Draws the leading gutter of row `index` in `rect`.
func _draw_lead(index: int, _data: Dictionary, rect: Rect2) -> void:
	draw_rect(rect, _colors[&"gutter_bg"])
	if changes != null:
		return
	var state: String = row_pick(index)
	if state.is_empty():
		return
	var box: Rect2 = _picks.box_rect(rect, rect.position.x + _padding * 0.5)
	if group_label.is_empty():
		_picks.draw(self, box, state)
	else:
		_picks.draw_group(self, box, group_label)


## The leading gutter of `row` was clicked.
func _lead_pressed(row: int, _mouse: InputEventMouseButton) -> void:
	if not pickable or row_pick(row).is_empty():
		return
	var lines: PackedInt32Array = PackedInt32Array()
	for data: Dictionary in _row_lines(row):
		lines.append(int(data.get("index", -1)))
	pick_clicked.emit(lines, row_pick(row) != "all")


## Whether the leading gutter of `row` can be clicked (the pointing hand).
func _lead_hot(row: int) -> bool:
	return pickable and not row_pick(row).is_empty()


## A colour drawn over the background of a line (none by default).
func _line_tint(_data: Dictionary) -> Color:
	return Color(0, 0, 0, 0)


## Width of a number gutter: `columns` number columns, the +/- mark, a space.
func _gutter_width(columns: int) -> float:
	return (_number_digits * columns + columns + 2) * _char_width + _padding * 2.0


## Where the +/- mark of `side`'s lines is drawn.
func _mark_x(side: int) -> float:
	var columns: int = 1 if side_by_side else number_columns
	return _side_span(side).x + _padding + (_number_digits * _char_width + _char_width) * columns


## The arrow of a moved run's first line under `at`: `(row, side)`, row -1
## for none.
func _moved_arrow_at(at: Vector2) -> Vector2i:
	var row: int = row_at(at)
	if row < 0 or not moved_source.is_valid():
		return Vector2i(-1, 0)
	var side: int = _side_at(at.x)
	var data: Dictionary = moved_line(row, side)
	if data.is_empty() or not bool(data.get("moved_first", false)):
		return Vector2i(-1, 0)
	var left: float = _mark_x(side) - _char_width * 0.5
	if at.x < left or at.x > left + _char_width * 2.0:
		return Vector2i(-1, 0)
	return Vector2i(row, side)


## The arrow on a moved run's first line, in the mark's cell `cell`: down
## (`direction` 1) when the other end is further down, else up.
func _draw_moved_arrow(cell: Rect2, direction: int, hovered: bool) -> void:
	var color: Color = _colors[&"moved_mark"]
	if hovered:
		draw_rect(Rect2(cell.position.x - _char_width * 0.35, cell.position.y + 1.0,
				_char_width * 1.7, cell.size.y - 2.0), Color(color, 0.22))
	var center: float = cell.position.x + cell.size.x / 2.0
	var half: float = minf(cell.size.y * 0.3, _char_width * 1.1)
	var top: float = cell.get_center().y - half
	var bottom: float = cell.get_center().y + half
	var tip: float = bottom if direction > 0 else top
	var wing: float = minf(_char_width * 0.45, half * 0.8)
	var back: float = tip - wing if direction > 0 else tip + wing
	var width: float = 1.5
	draw_line(Vector2(center, top), Vector2(center, bottom), color, width, true)
	draw_polyline(PackedVector2Array([Vector2(center - wing, back), Vector2(center, tip),
			Vector2(center + wing, back)]), color, width, true)


## Left edge and width of `side` (0 for the unified layout or the left side).
func _side_span(side: int) -> Vector2:
	var left: float = _lead_width()
	var width: float = content_width() - left
	if not side_by_side:
		return Vector2(left, width)
	var half: float = floorf(width / 2.0)
	return Vector2(left + half, width - half) if side == 1 else Vector2(left, half)


## Where column 0 of `side`'s text is drawn (0 = unified or left, 1 = right),
## before scrolling sideways.
func text_left(side: int) -> float:
	return _text_left(side)


func _text_left(side: int) -> float:
	return _side_span(side).x + _gutter_width(1 if side_by_side else number_columns)


## The side under `x` (always 0 unified).
func _side_at(x: float) -> int:
	return 1 if side_by_side and x >= _side_span(1).x else 0


## The `(row, column)` at `at` on `side`, clamped to the rows and the text.
func _position_at(at: Vector2, side: int) -> Vector2i:
	if row_count() == 0:
		return Vector2i(-1, 0)
	var row: int = int(floorf((at.y + scroll_offset()) / row_height()))
	if row < 0:
		return Vector2i(0, 0)
	if row >= row_count():
		return Vector2i(row_count() - 1, _line_length(row_count() - 1, side))
	var skip: int = int(_h_scroll.value / _char_width) if _char_width > 0.0 else 0
	var column: int = roundi((at.x - _text_left(side)) / maxf(_char_width, 1.0)) + skip
	return Vector2i(row, clampi(column, 0, _line_length(row, side)))


func _baseline(rect: Rect2) -> float:
	return rect.position.y + (rect.size.y + _font.get_ascent(_font_size) - _font.get_descent(_font_size)) / 2.0


## `[how, rect]` per expander button of a header row drawn from `left`.
## The end row (no text) is one button across the row.
func _expander_rects(data: Dictionary, left: float, rect: Rect2) -> Array:
	var out: Array = []
	var hows: Array = EXPANDERS.get(String(data.get("expand", "")), [])
	if hows.size() == 1 and String(data.get("text", "")).is_empty():
		out.append([hows[0], Rect2(left, rect.position.y, rect.end.x - left, rect.size.y)])
		return out
	var width: float = roundf(rect.size.y * EXPANDER_WIDTH)
	var x: float = left + _padding * 0.25
	for how: String in hows:
		out.append([how, Rect2(x, rect.position.y, width, rect.size.y)])
		x += width
	return out


## `[id, rect]` per button of an open change's row `row`: `discard` where the
## text starts, `close` at the right.
func change_bar_rects(row: int) -> Array:
	var top: float = row_top(row) - scroll_offset() + 1.0
	var height: float = row_height() - 2.0
	var label: float = _ui_font.get_string_size(tr("Discard"), HORIZONTAL_ALIGNMENT_LEFT, -1, _ui_font_size).x
	var width: float = roundf(label + _icon_side() + _padding * 2.5)
	var side: float = roundf(_icon_side() + _padding)
	return [["discard", Rect2(_text_left(0), top, width, height)],
			["close", Rect2(content_width() - side - _padding * 0.5, top, side, height)]]


## `[action, rect, label]` per button of a conflict header drawn in `rect`:
## right-aligned unified; side by side, each side's button next to the
## divider on its own half ("◀ Use main" | "Use topic ▶") and Both at the end.
func _block_rects(rect: Rect2) -> Array:
	var out: Array = []
	var top: float = rect.position.y + 1.0
	var height: float = rect.size.y - 2.0
	var gap: float = _padding * 0.5
	if side_by_side:
		var middle: float = _side_span(1).x
		var ours: String = SPLIT_ARROWS[0] + block_label("ours")
		var ours_width: float = _block_button_width(ours, false)
		out.append(["ours", Rect2(middle - gap - ours_width, top, ours_width, height), ours])
		var theirs: String = block_label("theirs") + SPLIT_ARROWS[1]
		out.append(["theirs", Rect2(middle + gap, top, _block_button_width(theirs, false), height), theirs])
		var both_width: float = _block_button_width(block_label("both"), true)
		out.append(["both", Rect2(rect.end.x - gap - both_width, top, both_width, height), block_label("both")])
		return out
	var x: float = rect.end.x - gap
	for action: String in ["both", "theirs", "ours"]:
		var label: String = block_label(action)
		var width: float = _block_button_width(label, action == "both")
		x -= width
		out.push_front([action, Rect2(x, top, width, height), label])
		x -= gap
	return out


## What a conflict header's button says: "Use main", "Use topic", "Both".
func block_label(action: String) -> String:
	if action == "both":
		return tr("Both")
	var side_name: String = side_names[0 if action == "ours" else 1] if side_names.size() == 2 else action
	if side_name.length() > BLOCK_NAME_CHARS:
		side_name = side_name.left(BLOCK_NAME_CHARS - 1) + "…"
	return tr("Use %s") % side_name


## Width of a block button showing `label` (and a ▾ when `menu`, else a swatch).
func _block_button_width(label: String, menu: bool) -> float:
	var width: float = _ui_font.get_string_size(label, HORIZONTAL_ALIGNMENT_LEFT, -1, _ui_font_size).x + _padding * 2.0
	if menu:
		width += _icon_side() + _padding * 0.25
	else:
		width += _swatch_side() + _padding * 0.5
	return roundf(width)


## Diameter of a block button's colour dot.
func _swatch_side() -> float:
	return roundf(row_height() * 0.4)


## Side of the icons drawn in a row.
func _icon_side() -> float:
	return minf(16.0, row_height() - 4.0)


## `[row, action]` of the conflict header button at `at`, or [].
func _block_at(at: Vector2) -> Array:
	var row: int = row_at(at)
	if row < 0:
		return []
	var data: Dictionary = _side_line(row, 0)
	if data.is_empty() or int(data.get("kind", -1)) != KIND_HUNK or int(data.get("block", -1)) < 0:
		return []
	var top: float = row * row_height() - scroll_offset()
	var rect: Rect2 = Rect2(_lead_width(), top, content_width() - _lead_width(), row_height())
	for entry: Array in _block_rects(rect):
		if (entry[1] as Rect2).has_point(at):
			return [row, entry[0]]
	return []


## `[row, how]` of the expander at `at`, or [].
func _expander_at(at: Vector2) -> Array:
	var row: int = row_at(at)
	if row < 0:
		return []
	var data: Dictionary = _side_line(row, 0)
	if data.is_empty() or int(data.get("kind", -1)) != KIND_HUNK:
		return []
	var top: float = row * row_height() - scroll_offset()
	var rect: Rect2 = Rect2(0.0, top, content_width(), row_height())
	for entry: Array in _expander_rects(data, _lead_width(), rect):
		if (entry[1] as Rect2).has_point(at):
			return [row, entry[0]]
	return []


# --- Data -----------------------------------------------------------------------


func _row_lines(row: int) -> Array[Dictionary]:
	var data: Dictionary = row_data(row)
	var out: Array[Dictionary] = []
	if not side_by_side:
		if not data.is_empty():
			out.append(data)
		return out
	var left: Dictionary = data.get("left", {})
	var right: Dictionary = data.get("right", {})
	if not left.is_empty():
		out.append(left)
	if not right.is_empty() and int(right.get("index", -1)) != int(left.get("index", -2)):
		out.append(right)
	return out


func _get_row_count() -> int:
	return _split_count if side_by_side else _line_count


func _prepare_rows(first: int, count: int) -> void:
	for index: int in range(first, first + count):
		if not _cache.has(index):
			var start: int = maxi(0, first - FETCH_MARGIN)
			_cache.clear()
			_fetch(start, first + count + FETCH_MARGIN - start)
			return
	# Scrolled sideways past what the rows on screen hold.
	var shown: Vector2i = _shown_columns()
	for index: int in range(first, first + count):
		var data: Dictionary = _cache[index]
		var held: bool = _holds(data["left"], shown.x, shown.y) and _holds(data["right"], shown.x, shown.y) \
				if side_by_side else _holds(data, shown.x, shown.y)
		if not held:
			_fetch(first, count)
			return


## The columns on screen: the first one, and past the last one.
func _shown_columns() -> Vector2i:
	if _char_width <= 0.0:
		return Vector2i(0, 0)
	var first: int = int(_h_scroll.value / _char_width)
	return Vector2i(first, first + ceili(size.x / _char_width) + 1)


func _fetch(start: int, count: int) -> void:
	var fetch: Callable = split_source if side_by_side else source
	if not fetch.is_valid():
		return
	var shown: Vector2i = _shown_columns()
	var rows: Array = fetch.call(start, count, Vector2i(maxi(0, shown.x - COLUMN_MARGIN), shown.y + COLUMN_MARGIN))
	var grew: bool = false
	for i: int in rows.size():
		var data: Dictionary = rows[i]
		_cache[start + i] = data
		var length: int = maxi(_line_width(data["left"]), _line_width(data["right"])) if side_by_side else _line_width(data)
		if length * _char_width > _widest:
			_widest = length * _char_width
			grew = true
	if grew:
		_update_h_range.call_deferred()


# --- Drawing --------------------------------------------------------------------


func _draw_row(index: int, rect: Rect2, _selected_row: bool) -> void:
	var data: Dictionary = _cache.get(index, {})
	if data.is_empty():
		return
	var lead: float = _lead_width()
	if lead > 0.0:
		_draw_lead(index, data, Rect2(rect.position, Vector2(lead, rect.size.y)))
		rect = Rect2(rect.position + Vector2(lead, 0.0), Vector2(rect.size.x - lead, rect.size.y))
	if _choice_rows.x >= 0 and index >= _choice_rows.x and index < _choice_rows.x + _choice_rows.y:
		_draw_choice(index, rect)
		return
	_draw_line_row(data, index, rect)


## A row of the diff (after the checkbox gutter).
func _draw_line_row(data: Dictionary, index: int, rect: Rect2) -> void:
	if not side_by_side:
		_draw_side(data, index, 0, rect, number_columns)
		return
	var left: Dictionary = data["left"]
	var right: Dictionary = data["right"]
	if int(left.get("kind", -1)) in [KIND_HUNK, KIND_BASE] or String(left.get("marker", "")) in SPANNING_MARKERS:
		_draw_side(left, index, 0, rect, 1)
		return
	var half: float = floorf(rect.size.x / 2.0)
	_draw_side(left, index, 0, Rect2(rect.position, Vector2(half, rect.size.y)), 1)
	_draw_side(right, index, 1, Rect2(rect.position + Vector2(half, 0.0), Vector2(rect.size.x - half, rect.size.y)), 1)


## A row a block choice just wrote: the row, a fading highlight, and on the
## first one "✓ Used main" and Undo while they show.
func _draw_choice(index: int, rect: Rect2) -> void:
	_draw_line_row(_cache.get(index, {}), index, rect)
	if flash_strength > 0.0:
		var flash: Color = _colors[&"choice_flash"]
		draw_rect(rect, Color(flash, flash.a * flash_strength))
	if index != _choice_rows.x or not choice_undo_shown():
		return
	var button: Rect2 = choice_undo_rect()
	var icon_side: float = _icon_side()
	var font_size: int = _ui_font_size
	var label_width: float = _ui_font.get_string_size(_choice_text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
	var pill: Rect2 = Rect2(button.position.x - label_width - icon_side - _padding * 2.0, button.position.y,
			button.end.x - button.position.x + label_width + icon_side + _padding * 2.0, button.size.y)
	draw_rect(pill.grow(2.0), _colors[&"empty_bg"])
	var baseline: float = rect.position.y + (rect.size.y + _ui_font.get_ascent(font_size) - _ui_font.get_descent(font_size)) / 2.0
	var x: float = pill.position.x + _padding * 0.5
	draw_texture_rect(AppTheme.icon(&"StatusSuccess"), Rect2(x, rect.get_center().y - icon_side / 2.0, icon_side, icon_side),
			false)
	x += icon_side + _padding * 0.5
	draw_string(_ui_font, Vector2(x, baseline), _choice_text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, _colors[&"block_header_color"])
	draw_style_box(_button_hover_box if _choice_hover else _button_box, button)
	x = button.position.x + _padding
	draw_texture_rect(AppTheme.icon(&"Undo"), Rect2(x, rect.get_center().y - icon_side / 2.0, icon_side, icon_side), false,
			_colors[&"block_button_color"])
	draw_string(_ui_font, Vector2(x + icon_side + _padding * 0.5, baseline), tr("Undo"), HORIZONTAL_ALIGNMENT_LEFT, -1, font_size,
			_colors[&"block_button_color"])


## Draws one line of `row` in `rect`: background, number gutter (`columns`
## 2 = old and new numbers; 1 = the side's own number; a header's expanders
## instead), mark (a conflict side's bar) and text.
func _draw_side(data: Dictionary, row: int, side: int, rect: Rect2, columns: int) -> void:
	var gutter: float = _gutter_width(columns)
	if data.is_empty():
		draw_rect(rect, _colors[&"empty_bg"])
		return
	var kind: int = int(data["kind"])
	var conflict_side: String = String(data.get("side", "")) if int(data.get("block", -1)) >= 0 else ""
	var moved: bool = data.has("moved")
	var bg: Color = _colors[&"moved_bg"] if moved else _row_bg(kind, conflict_side)
	if bg.a > 0.0:
		draw_rect(rect, bg)
	var tint: Color = _line_tint(data)
	if tint.a > 0.0:
		draw_rect(rect, tint)
		# The text reads on the tinted line (see `_table`).
		bg = _colors[&"background"].blend(bg).blend(tint)
	if kind == KIND_MARKER:
		_draw_marker(data, rect, gutter)
		return
	if kind == KIND_BAR:
		_draw_change_bar(row, rect)
		return
	var baseline: float = _baseline(rect)
	if kind == KIND_HUNK and int(data.get("block", -1)) >= 0:
		_draw_block_header(data, row, rect)
		return
	if kind == KIND_HUNK:
		var span: Vector2 = _draw_expanders(data, row, rect)
		var text_rect: Rect2 = Rect2(rect.position, Vector2(span.y - rect.position.x, rect.size.y))
		_draw_text(data, kind, row, side, maxf(rect.position.x + gutter, span.x), text_rect, baseline, bg)
		return
	draw_rect(Rect2(rect.position, Vector2(gutter, rect.size.y)), _colors[&"gutter_bg"])
	if tint.a > 0.0:
		draw_rect(Rect2(rect.position, Vector2(gutter, rect.size.y)), tint)
	var x: float = rect.position.x + _padding
	var column: float = _number_digits * _char_width
	var numbers: Array[int] = [int(data["old"]), int(data["new"])]
	if columns == 1:
		# One column over the whole width: an empty file's line 1 is only new.
		numbers = [int(data["new"]) if side == 1 or (not side_by_side and numbers[0] <= 0) else numbers[0]]
	for i: int in numbers.size():
		if numbers[i] > 0:
			var text: String = str(numbers[i])
			# Right-aligned by hand: a width limit can drop the last glyph.
			var right: float = x + column * (i + 1) + _char_width * i
			draw_string(_font, Vector2(right - text.length() * _char_width, baseline), text,
					HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size, _colors[&"line_number_color"])
	if conflict_side in ["ours", "theirs", "base"]:
		draw_rect(Rect2(rect.position, Vector2(CONFLICT_BAR_WIDTH, rect.size.y)), _colors[StringName(conflict_side + "_mark")])
		_draw_text(data, kind, row, side, rect.position.x + gutter, rect, baseline, bg)
		# Side by side, the column says the side; only the base gets a tag.
		if (conflict_side == "base" or not side_by_side) \
				and String(_side_line(row - 1, side).get("side", "")) != conflict_side:
			_draw_side_tag(conflict_side, rect, bg)
		return
	var mark: String = String({KIND_ADDED: "+", KIND_REMOVED: "-", KIND_BASE: "|"}.get(kind, ""))
	var mark_x: float = x + (column + _char_width) * columns
	if moved and bool(data.get("moved_first", false)):
		_draw_moved_arrow(Rect2(mark_x, rect.position.y, _char_width, rect.size.y), int(data["moved"]),
				_moved_hover == Vector2i(row, side))
	elif moved:
		draw_string(_font, Vector2(mark_x, baseline), mark, HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size,
				_colors[&"moved_mark"])
	elif not mark.is_empty():
		var mark_color: Color = _colors[&"base_mark"]
		if kind == KIND_ADDED:
			mark_color = _colors[&"added_mark"]
		elif kind == KIND_REMOVED:
			mark_color = _colors[&"removed_mark"]
		draw_string(_font, Vector2(mark_x, baseline), mark,
				HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size, mark_color)
	_draw_text(data, kind, row, side, rect.position.x + gutter, rect, baseline, bg)


## A marker row, drawn like a hunk header: what it notes in the code font,
## muted, where the lines' text starts.
func _draw_marker(data: Dictionary, rect: Rect2, gutter: float) -> void:
	var left: float = rect.position.x + gutter
	draw_string(_font, Vector2(left, _baseline(rect)), marker_label(data), HORIZONTAL_ALIGNMENT_LEFT,
			maxf(0.0, rect.end.x - _padding - left), _font_size, _colors[&"hunk_color"])


## An open change's row: Discard, greyed while it can't run, and ×.
func _draw_change_bar(row: int, rect: Rect2) -> void:
	var side: float = _icon_side()
	var baseline: float = rect.position.y \
			+ (rect.size.y + _ui_font.get_ascent(_ui_font_size) - _ui_font.get_descent(_ui_font_size)) / 2.0
	for entry: Array in change_bar_rects(row):
		var id: String = entry[0]
		var button: Rect2 = entry[1]
		var runs: bool = id == "close" or changes.can_discard_open()
		var hovered: bool = runs and changes.hovered_button() == id
		if id == "discard" or hovered:
			draw_style_box(_button_hover_box if hovered else _button_box, button)
		var color: Color = _colors[&"block_button_color"] if runs else _colors[&"expander_color"]
		var left: float = button.get_center().x - side / 2.0 if id == "close" else button.position.x + _padding
		draw_texture_rect(Actions.icon(&"files.discard_change") if id == "discard" else AppTheme.icon(&"Close"),
				Rect2(left, button.get_center().y - side / 2.0, side, side), false, color)
		if id == "discard":
			draw_string(_ui_font, Vector2(left + side + _padding * 0.5, baseline), tr("Discard"),
					HORIZONTAL_ALIGNMENT_LEFT, -1, _ui_font_size, color)


## What a marker row says: "No newline at end of file", "Line endings:
## CRLF → LF (6 lines)", "Byte order mark added" or "Encoding: UTF-8 →
## UTF-16 LE".
static func marker_label(data: Dictionary) -> String:
	match String(data.get("marker", "")):
		"line_endings":
			return endings_label(data)
		"bom":
			return bom_label(String(data.get("change", "")))
		"encoding":
			return encoding_label(data)
	return TranslationServer.translate("No newline at end of file")


## "Byte order mark added" or "Byte order mark removed".
static func bom_label(change: String) -> String:
	return TranslationServer.translate("Byte order mark removed" if change == "removed" else "Byte order mark added")


## "Encoding: UTF-8 → UTF-16 LE" from `encoding` (`from`, `to`).
static func encoding_label(encoding: Dictionary) -> String:
	return String(TranslationServer.translate("Encoding: %s → %s")) % [
		String(encoding.get("from", "")), String(encoding.get("to", ""))]


## "Line endings: CRLF → LF (6 lines)" from `endings` (`from`, `to`, `lines`).
static func endings_label(endings: Dictionary) -> String:
	var change: String = String(TranslationServer.translate("Line endings: %s → %s")) % [
		endings_name(String(endings.get("from", ""))), endings_name(String(endings.get("to", "")))]
	return "%s (%s)" % [change, lines_text(int(endings.get("lines", 0)))]


## "1 line" or "N lines".
static func lines_text(lines: int) -> String:
	return String(TranslationServer.translate("1 line")) if lines == 1 else String(TranslationServer.translate("%d lines")) % lines


## `LF`, `CRLF`, or "Mixed" for `mixed`.
static func endings_name(id: String) -> String:
	return String(TranslationServer.translate("Mixed")) if id == "mixed" else id


## Draws a header's expander buttons and what they show (right-aligned; on
## the end row, after its icon); returns where the header text can start and
## end.
func _draw_expanders(data: Dictionary, row: int, rect: Rect2) -> Vector2:
	var end: float = rect.position.x
	var label: String = expander_label(row)
	var label_left: float = -1.0
	var any_hovered: bool = false
	for entry: Array in _expander_rects(data, rect.position.x, rect):
		var how: String = entry[0]
		var button: Rect2 = entry[1]
		var hovered: bool = _hover == [row, how]
		any_hovered = any_hovered or hovered
		if hovered:
			draw_rect(button.grow_individual(0.0, -1.0, 0.0, -1.0), _colors[&"expander_hover_bg"])
		var icon: Texture2D = AppTheme.icon(EXPANDER_ICONS[how])
		var side: float = minf(16.0, button.size.y - 4.0)
		var icon_width: float = roundf(button.size.y * EXPANDER_WIDTH)
		var icon_center: Vector2 = Vector2(button.position.x + icon_width / 2.0, button.get_center().y)
		var icon_rect: Rect2 = Rect2(icon_center - Vector2(side, side) / 2.0, Vector2(side, side))
		draw_texture_rect(icon, icon_rect, false,
				_colors[&"expander_hover_color"] if hovered else _colors[&"expander_color"])
		end = button.position.x + icon_width + _padding * 0.5
		if button.size.x > icon_width:
			label_left = end
	if label.is_empty():
		return Vector2(end, rect.end.x)
	var color: Color = _colors[&"expander_hover_color"] if any_hovered else _colors[&"expander_color"]
	var label_width: float = _font.get_string_size(label, HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size).x
	var x: float = label_left if label_left >= 0.0 else rect.end.x - label_width - _padding
	if label_left < 0.0 and x < end + _char_width * 20.0:
		return Vector2(end, rect.end.x)
	draw_string(_font, Vector2(x, _baseline(rect)), label, HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size, color)
	return Vector2(end, x - _padding)


## A conflict header across `rect`: the conflict icon and "Conflict 1 of 3"
## in the UI font, then the block's buttons (each side's with its colour).
func _draw_block_header(data: Dictionary, row: int, rect: Rect2) -> void:
	var icon_side: float = _icon_side()
	var x: float = rect.position.x + _padding
	var icon_rect: Rect2 = Rect2(x, rect.get_center().y - icon_side / 2.0, icon_side, icon_side)
	draw_texture_rect(AppTheme.tintable_icon(&"GitConflict"), icon_rect, false, _colors[&"block_icon_color"])
	x += icon_side + _padding * 0.5
	var baseline: float = rect.position.y \
			+ (rect.size.y + _ui_font.get_ascent(_ui_font_size) - _ui_font.get_descent(_ui_font_size)) / 2.0
	var buttons: Array = _block_rects(rect)
	var limit: float = (buttons[0][1] as Rect2).position.x - _padding
	var title: String = tr("Conflict %d of %d") % [int(data["block"]) + 1, block_count] if block_count > 0 \
			else String(data.get("text", ""))
	draw_string(_ui_font, Vector2(x, baseline), title, HORIZONTAL_ALIGNMENT_LEFT,
			maxf(0.0, limit - x), _ui_font_size, _colors[&"block_header_color"])
	if caret_shown() and row == _sel_to.x:
		_caret_box = Rect2(rect.position + Vector2(0.0, 1.0), Vector2(2.0, rect.size.y - 2.0))
	var color: Color = _colors[&"block_button_color"]
	for entry: Array in buttons:
		var action: String = entry[0]
		var button: Rect2 = entry[1]
		draw_style_box(_button_hover_box if _block_hover == [row, action] else _button_box, button)
		var text_x: float = button.position.x + _padding
		var label: String = entry[2]
		if action == "both":
			draw_string(_ui_font, Vector2(text_x, baseline), label, HORIZONTAL_ALIGNMENT_LEFT, -1, _ui_font_size, color)
			var arrow: Rect2 = Rect2(button.end.x - _padding * 0.75 - icon_side, button.get_center().y - icon_side / 2.0,
					icon_side, icon_side)
			draw_texture_rect(AppTheme.icon(&"ChevronDown"), arrow, false, color)
			continue
		# The swatch goes right before the name, after a leading arrow.
		if label.begins_with(SPLIT_ARROWS[0]):
			draw_string(_ui_font, Vector2(text_x, baseline), SPLIT_ARROWS[0], HORIZONTAL_ALIGNMENT_LEFT, -1,
					_ui_font_size, color)
			text_x += _ui_font.get_string_size(SPLIT_ARROWS[0], HORIZONTAL_ALIGNMENT_LEFT, -1, _ui_font_size).x
			label = label.trim_prefix(SPLIT_ARROWS[0])
		var swatch: float = _swatch_side()
		draw_circle(Vector2(text_x + swatch / 2.0, button.get_center().y), swatch / 2.0, _colors[StringName(action + "_mark")],
				true, -1.0, true)
		text_x += swatch + _padding * 0.5
		draw_string(_ui_font, Vector2(text_x, baseline), label, HORIZONTAL_ALIGNMENT_LEFT, -1, _ui_font_size, color)


## The line's text from `left`, scrolled sideways: changed-word background,
## selection, then syntax-colored pieces, clipped to `rect`; the caret. Each
## piece takes its colour from the table of what it is drawn on (`bg`, the
## row's background, or the changed words' and the selection over it).
func _draw_text(data: Dictionary, kind: int, row: int, side: int, left: float, rect: Rect2, baseline: float,
		bg: Color) -> void:
	var text: String = String(data["text"])
	# Columns count from the line's start; `text` starts at column `at`.
	var at: int = int(data.get("at", 0))
	var length: int = _line_width(data)
	var skip: int = int(_h_scroll.value / _char_width) if _char_width > 0.0 and kind != KIND_HUNK else 0
	var right: float = rect.end.x
	var last: int = skip + ceili(maxf(0.0, right - left) / maxf(_char_width, 1.0))
	var column_x: Callable = func(column: int) -> float: return left + (column - skip) * _char_width
	# Tinted columns under the text: `[start, end, colour]`, never overlapping
	# (the changed words, or the search matches of `marks`).
	var tints: Array[Array] = []
	var hl: PackedInt32Array = data.get("hl", PackedInt32Array())
	if hl.size() == 2 and hl[1] > hl[0]:
		var hl_bg: StringName = &"added_hl_bg" if kind == KIND_ADDED else &"removed_hl_bg"
		tints.append([hl[0], hl[1], _colors[&"moved_hl_bg" if data.has("moved") else hl_bg]])
	var marks: PackedInt32Array = data.get("marks", PackedInt32Array())
	var mark_bg: Color = _colors[&"match_current_bg"] if bool(data.get("current", false)) else _colors[&"match_bg"]
	for i: int in range(_first_range(marks, skip), marks.size() - 1, 2):
		if marks[i] > last:
			break
		if marks[i + 1] > marks[i]:
			tints.append([marks[i], marks[i + 1], mark_bg])
	# The find bar's matches go over the changed words: first, so the text
	# on them takes their colours.
	var found: PackedInt32Array = data.get("found", PackedInt32Array())
	# The matches' own columns, where text that is not the file's splits them.
	var found_in: PackedInt32Array = data.get("found_in", found)
	var found_tints: Array[Array] = []
	for i: int in range(_first_range(found, skip), found.size() - 1, 2):
		if found[i] > last:
			break
		if found[i + 1] > found[i]:
			var current: bool = row == find_current.x and side == find_current.y and found_in[i] == find_current.z
			found_tints.append([found[i], found[i + 1],
					_colors[&"find_current_bg"] if current else _colors[&"find_bg"]])
	var spans: Array[Array] = tints.duplicate()
	spans.append_array(found_tints)
	found_tints.append_array(tints)
	tints = found_tints
	var selected: Vector2i = _selected_columns(row, side, length)
	if selected.x >= 0:
		spans.append([selected.x, selected.y, _colors[&"selection_bg"]])
	for span: Array in spans:
		var from: float = maxf(column_x.call(maxi(int(span[0]), skip)), left)
		var to: float = minf(column_x.call(int(span[1])), right)
		if to > from:
			draw_rect(Rect2(from, rect.position.y, to - from, rect.size.y), span[2])
	var under: Color = bg if bg.a >= 1.0 else _colors[&"background"].blend(bg)
	var edges: PackedInt32Array = PackedInt32Array()
	for tint: Array in tints:
		edges.append_array([int(tint[0]), int(tint[1])])
	if selected.x >= 0:
		edges.append_array([selected.x, selected.y])
	var base: int = _syntax.size() + (1 if kind == KIND_HUNK else 0)
	# The row's own table; pieces under the changed words or the selection
	# look theirs up.
	var row_table: PackedColorArray = _table(under)
	var past_right: bool = false
	for segment: Array in _segments(at, at + text.length(), data.get("syntax", PackedInt32Array()), base):
		var start: int = maxi(int(segment[0]), skip)
		var end: int = int(segment[1])
		while start < end:
			var x: float = column_x.call(start)
			if x >= right:
				past_right = true
				break
			var stop: int = end
			var table: PackedColorArray = row_table
			if not edges.is_empty():
				for edge: int in edges:
					if edge > start and edge < stop:
						stop = edge
				var tint_bg: Color = Color(0, 0, 0, 0)
				for tint: Array in tints:
					if start >= int(tint[0]) and start < int(tint[1]):
						tint_bg = tint[2]
						break
				var in_tint: bool = tint_bg.a > 0.0
				var in_selection: bool = selected.x >= 0 and start >= selected.x and start < selected.y
				if in_tint or in_selection:
					var piece_bg: Color = tint_bg if in_tint else under
					if in_selection:
						piece_bg = piece_bg.blend(_colors[&"selection_bg"])
					table = _table(piece_bg)
			var chars: int = mini(stop - start, int((right - x) / _char_width) + 1)
			draw_string(_font, Vector2(x, baseline), text.substr(start - at, chars), HORIZONTAL_ALIGNMENT_LEFT, -1,
					_font_size, table[int(segment[2])])
			start = stop
		if past_right:
			break
	if not _link.is_empty() and row == int(_link["row"]) and side == int(_link["side"]):
		var from: float = maxf(column_x.call(maxi(int(_link["start"]), skip)), left)
		var to: float = minf(column_x.call(int(_link["end"])), right)
		if to > from:
			draw_rect(Rect2(from, roundf(baseline) + 2.0, to - from, 1.0), row_table[_syntax.size()])
	if caret_shown() and row == _sel_to.x and side == _sel_side:
		var caret: float = column_x.call(_sel_to.y)
		if caret >= left and caret < right:
			_caret_box = Rect2(caret, rect.position.y + 2.0, 1.0, rect.size.y - 4.0)


## The first of the `[start, end)` pairs in `ranges` that ends at column
## `column` or after it.
static func _first_range(ranges: PackedInt32Array, column: int) -> int:
	var i: int = ranges.bsearch(column)
	return i - i % 2


## `[start, end, index]` runs covering columns `at` to `length`: syntax tokens
## by their kind's index in a `_table`, the gaps and plain kinds by `base`.
func _segments(at: int, length: int, syntax: PackedInt32Array, base: int) -> Array:
	var out: Array = []
	for i: int in range(0, syntax.size() - 2, 3):
		var start: int = clampi(syntax[i], at, length)
		var end: int = clampi(syntax[i + 1], start, length)
		if start > at:
			out.append([at, start, base])
		var kind: int = syntax[i + 2]
		var plain: bool = kind < 0 or kind >= _syntax.size() or _syntax[kind].a == 0.0
		out.append([start, end, base if plain else kind])
		at = end
	if at < length:
		out.append([at, length, base])
	return out


## The text colours readable on the opaque `background`: one per syntax
## kind, then plain text and hunk text (see `_tables`).
func _table(background: Color) -> PackedColorArray:
	var table: PackedColorArray = _tables.get(background, PackedColorArray())
	if table.is_empty():
		var colors: PackedColorArray = _syntax.duplicate()
		colors.append(_colors[&"text_color"])
		colors.append(_colors[&"hunk_color"])
		table = AppTheme.readable_colors(colors, background)
		_tables[background] = table
	return table


## The background of a line of `kind`; a conflict's ours and theirs (`side`)
## have their own.
func _row_bg(kind: int, side: String = "") -> Color:
	if side == "ours" or side == "theirs":
		return _colors[StringName(side + "_bg")]
	match kind:
		KIND_HUNK:
			return _colors[&"block_header_bg"] if side == "header" else _colors[&"hunk_bg"]
		KIND_MARKER:
			return _colors[&"hunk_bg"]
		KIND_BAR:
			return _colors[&"block_header_bg"]
		KIND_ADDED:
			return _colors[&"added_bg"]
		KIND_REMOVED:
			return _colors[&"removed_bg"]
		KIND_BASE:
			return _colors[&"base_bg"]
	return Color(0, 0, 0, 0)


# --- Input ----------------------------------------------------------------------


## Ctrl pressed or let go with the mouse resting on a name, wherever the
## keyboard focus is.
func _input(event: InputEvent) -> void:
	var key: InputEventKey = event as InputEventKey
	if key == null or key.echo or _mouse_at.x < 0.0 or not key.keycode in [KEY_CTRL, KEY_META]:
		return
	if key.keycode == (KEY_META if OS.has_feature("macos") else KEY_CTRL):
		_set_link(_link_under(_mouse_at) if key.pressed and is_visible_in_tree() else {})


func _gui_input(event: InputEvent) -> void:
	if (event is InputEventMouseButton or event is InputEventKey) and event.is_pressed():
		finish_ease()
		_pointed = {}
	var key: InputEventKey = event as InputEventKey
	# Escape closes the find bar, then the open change, then leaves the text.
	if key != null and key.pressed and key.keycode == KEY_ESCAPE and changes != null \
			and (find == null or not find.is_open()) and changes.close():
		accept_event()
		return
	if key != null and key.pressed and key.keycode == KEY_ESCAPE and changes != null \
			and find != null and find.is_open():
		find.close()
		accept_event()
		return
	# A text caret on the file's lines takes the editing keys.
	if key != null and editor != null and editor.handle_key(key):
		accept_event()
		return
	if key != null and key.pressed and key.keycode == KEY_C and key.is_command_or_control_pressed():
		copy_selection()
		accept_event()
		return
	if key != null and key.pressed and key.keycode == KEY_ESCAPE and find != null and find.is_open():
		find.close()
		accept_event()
		return
	if key != null and key.pressed and key.shift_pressed and key.keycode in [KEY_LEFT, KEY_RIGHT] \
			and row_count() > 0:
		var caret: Vector2i = _sel_to if _sel_to.x >= 0 else Vector2i(maxi(cursor, 0), 0)
		var from: Vector2i = _sel_from if _sel_from.x >= 0 else caret
		var to: Vector2i = _step(caret, key.keycode == KEY_RIGHT, key.is_command_or_control_pressed())
		_keyboard_caret = true
		_caret.restart()
		_select_span(from, to)
		scroll_to_row(to.x)
		accept_event()
		return
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion != null:
		_on_mouse_motion(motion)
		return
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse != null and mouse.button_index == MOUSE_BUTTON_LEFT:
		if mouse.pressed:
			_on_left_press(mouse)
		else:
			_dragging = false
		accept_event()
		return
	if mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_RIGHT:
		_on_right_press(mouse)
		accept_event()
		return
	if ThemeManager.code_wheel(self, event):
		accept_event()
		return
	if mouse != null and mouse.pressed and mouse.shift_pressed \
			and mouse.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
		var direction: float = -1.0 if mouse.button_index == MOUSE_BUTTON_WHEEL_UP else 1.0
		_h_scroll.value += direction * _char_width * 8.0
		accept_event()
		return
	if mouse != null and mouse.pressed and mouse.button_index in [MOUSE_BUTTON_WHEEL_LEFT, MOUSE_BUTTON_WHEEL_RIGHT]:
		var direction: float = -1.0 if mouse.button_index == MOUSE_BUTTON_WHEEL_LEFT else 1.0
		_h_scroll.value += direction * _char_width * 8.0
		accept_event()
		return
	super(event)


func _on_left_press(mouse: InputEventMouseButton) -> void:
	grab_focus()
	var at: Vector2 = mouse.position
	var row: int = row_at(at)
	if changes != null:
		if changes.press(at):
			return
	elif at.x < _lead_width() and row >= 0:
		_lead_pressed(row, mouse)
		return
	var expander: Array = _expander_at(at)
	if not expander.is_empty():
		press_expander(int(expander[0]), String(expander[1]))
		return
	var block_button: Array = _block_at(at)
	if not block_button.is_empty():
		select_only(int(block_button[0]))
		press_block(int(block_button[0]), String(block_button[1]))
		return
	var arrow: Vector2i = _moved_arrow_at(at)
	if arrow.x >= 0:
		jump_to_moved(arrow.x, arrow.y)
		return
	if choice_undo_rect().has_point(at):
		clear_choice()
		undo_choice_requested.emit()
		return
	_keyboard_caret = false
	if mouse.is_command_or_control_pressed():
		var picked: Dictionary = _link_under(at)
		if not picked.is_empty():
			_follow(picked, _position_at(at, int(picked["side"])))
			return
	var now: int = Time.get_ticks_msec()
	var repeated: bool = now - _last_click_msec < MULTI_CLICK_MSEC \
			and at.distance_to(_last_click_at) < MULTI_CLICK_DISTANCE
	_clicks = _clicks % 3 + 1 if repeated else 1
	_last_click_msec = now
	_last_click_at = at
	var extend: bool = mouse.shift_pressed and _sel_to.x >= 0 and _clicks == 1
	if not extend:
		_sel_side = _side_at(at.x)
	var spot: Vector2i = _position_at(at, _sel_side)
	if spot.x < 0:
		return
	_dragging = true
	_drag_mouse = at
	match _clicks:
		2:
			var word: Array[Vector2i] = _word_at(spot)
			_drag_unit = Unit.WORD
			_unit_from = word[0]
			_unit_to = word[1]
			_select_span(word[0], word[1])
		3:
			_drag_unit = Unit.LINE
			_select_lines(spot.x, spot.x)
			_unit_from = _sel_from
			_unit_to = _sel_to
		_:
			_drag_unit = Unit.CHAR
			_select_span(_sel_from if extend else spot, spot)
	_anchor = spot.x
	if editor != null:
		editor.pointer_selected()


## Ctrl+click on `picked` (`name_at`): the caret goes there and its
## definition is looked up; the focus stays.
func _follow(picked: Dictionary, spot: Vector2i) -> void:
	_sel_side = int(picked["side"])
	_clicks = 0
	_select_span(spot, spot)
	_anchor = spot.x
	if editor != null:
		editor.pointer_selected()
	_set_link({})
	Actions.run_by_pointer(&"definition.open", self)


## Right-click outside the selection selects the clicked line, so the menu
## acts on what it shows.
func _on_right_press(mouse: InputEventMouseButton) -> void:
	grab_focus()
	var row: int = row_at(mouse.position)
	if row < 0:
		return
	if context_menu_requested.get_connections().is_empty():
		return
	if not selected_rows().has(row):
		_sel_side = _side_at(mouse.position.x)
		if is_editing() and _sel_side == edit_side() and editable_line(row) >= 0:
			# Editing: the caret moves to the click, as a left click would.
			var spot: Vector2i = _position_at(mouse.position, _sel_side)
			_select_span(spot, spot)
			editor.pointer_selected()
		elif changes != null and changes.is_extra(row):
			# Its Copy takes every old line.
			_collapse(row)
		else:
			select_only(row)
	_pointed = _name_under(mouse.position)
	context_menu_requested.emit(row, mouse.position)


func _on_mouse_motion(motion: InputEventMouseMotion) -> void:
	if _dragging and (motion.button_mask & MOUSE_BUTTON_MASK_LEFT) != 0:
		_drag_mouse = motion.position
		_drag_to(motion.position)
		set_process(true)
		return
	_dragging = false
	_mouse_at = motion.position
	if changes != null and changes.hover(motion.position):
		_set_link({})
		mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		return
	var expander: Array = _expander_at(motion.position)
	_set_hover(expander)
	_set_link(_link_under(motion.position) if motion.is_command_or_control_pressed() else {})
	var block_button: Array = _block_at(motion.position)
	if block_button != _block_hover:
		_block_hover = block_button
		if expander.is_empty():
			tooltip_text = _block_tip(String(block_button[1])) if not block_button.is_empty() else ""
		queue_redraw()
	if not block_button.is_empty():
		mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		return
	var arrow: Vector2i = _moved_arrow_at(motion.position)
	if arrow != _moved_hover:
		_moved_hover = arrow
		if expander.is_empty() and block_button.is_empty():
			tooltip_text = moved_tip(arrow.x, arrow.y) if arrow.x >= 0 else ""
		queue_redraw()
	if arrow.x >= 0:
		mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		return
	var over_undo: bool = choice_undo_rect().has_point(motion.position)
	if over_undo != _choice_hover:
		_choice_hover = over_undo
		tooltip_text = Actions.tooltip(&"conflict.undo") if over_undo else ""
		queue_redraw()
	if over_undo:
		mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		return
	var over_box: bool = motion.position.x < _lead_width() \
			and row_at(motion.position) >= 0 and _lead_hot(row_at(motion.position))
	if not expander.is_empty() or over_box or not _link.is_empty():
		mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	elif motion.position.x >= _text_left(_side_at(motion.position.x)) and row_at(motion.position) >= 0:
		mouse_default_cursor_shape = Control.CURSOR_IBEAM
	else:
		mouse_default_cursor_shape = Control.CURSOR_ARROW


## The name of a conflict side (`ours`, `theirs`, `base`) at the right of
## `rect`, on its first line, over a pill of the line's background `bg`.
func _draw_side_tag(conflict_side: String, rect: Rect2, bg: Color) -> void:
	var text: String = _side_tag(conflict_side)
	var tag_size: int = _ui_font_size - 2
	var width: float = _tag_width(text)
	var pill: Rect2 = Rect2(rect.end.x - width - _padding * 0.5, rect.position.y + 2.0, width, rect.size.y - 4.0)
	draw_rect(pill.grow_individual(_padding * 0.5, 2.0, _padding * 0.5, 2.0), bg if bg.a > 0.0 else _colors[&"empty_bg"])
	var baseline: float = pill.position.y + (pill.size.y + _ui_font.get_ascent(tag_size) - _ui_font.get_descent(tag_size)) / 2.0
	draw_string(_ui_font, Vector2(pill.position.x + _padding * 0.5, baseline), text, HORIZONTAL_ALIGNMENT_LEFT, -1, tag_size,
			_colors[StringName(conflict_side + "_mark")])


func _side_tag(conflict_side: String) -> String:
	if conflict_side == "base" or side_names.size() != 2:
		return conflict_side
	return side_names[0 if conflict_side == "ours" else 1]


func _tag_width(text: String) -> float:
	return _ui_font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, _ui_font_size - 2).x + _padding


## A block button's tooltip: what it keeps and its shortcut.
func _block_tip(action: String) -> String:
	var tip: String = tr(BLOCK_TIPS.get(action, ""))
	if action != "both":
		tip = tip % (side_names[0 if action == "ours" else 1] if side_names.size() == 2 else action)
	return TooltipCard.text_for(tip, Actions.shortcut_text(BLOCK_ACTIONS.get(action, &"")))


func _set_hover(expander: Array) -> void:
	if expander != _hover:
		_hover = expander
		tooltip_text = tr(EXPANDER_TIPS.get(String(expander[1]), "")) if not expander.is_empty() else ""
		queue_redraw()


## Extends the selection to `at`, by the unit the drag started with.
func _drag_to(at: Vector2) -> void:
	var spot: Vector2i = _position_at(at, _sel_side)
	if spot.x < 0:
		return
	var before: bool = spot.x < _unit_from.x or (spot.x == _unit_from.x and spot.y < _unit_from.y)
	var from: Vector2i = _sel_from
	var to: Vector2i = spot
	match _drag_unit:
		Unit.WORD:
			var word: Array[Vector2i] = _word_at(spot)
			from = _unit_to if before else _unit_from
			to = word[0] if before else word[1]
		Unit.LINE:
			from = _unit_to if before else _unit_from
			to = Vector2i(spot.x, 0) if before else Vector2i(spot.x, _line_length(spot.x, _sel_side))
	if from != _sel_from or to != _sel_to:
		_select_span(from, to)
		if editor != null:
			editor.pointer_selected()


## While dragging past an edge, scrolls towards the mouse and extends the
## selection.
func _process(delta: float) -> void:
	if not _dragging:
		set_process(false)
		return
	var dy: float = 0.0
	if _drag_mouse.y < 0.0:
		dy = _drag_mouse.y
	elif _drag_mouse.y > size.y:
		dy = _drag_mouse.y - size.y
	var dx: float = 0.0
	var span: Vector2 = _side_span(_sel_side)
	if _drag_mouse.x < _text_left(_sel_side) and _h_scroll.value > 0.0:
		dx = _drag_mouse.x - _text_left(_sel_side)
	elif _drag_mouse.x > span.x + span.y:
		dx = _drag_mouse.x - span.x - span.y
	if dy == 0.0 and dx == 0.0:
		set_process(false)
		return
	if dy != 0.0 and is_driven():
		scroll_by_host.call(dy * DRAG_SCROLL_RATE * delta)
	else:
		set_scroll_offset(scroll_offset() + dy * DRAG_SCROLL_RATE * delta)
	_h_scroll.value += dx * DRAG_SCROLL_RATE * delta
	_drag_to(_drag_mouse)


## Up on the first row and Down on the last go on into the neighbouring
## card (`crosses_edges`); other keys as VirtualList has them.
func _handle_key(key: InputEventKey) -> void:
	if crosses_edges and not key.shift_pressed and row_count() > 0:
		if key.is_action("ui_down") and cursor >= row_count() - 1:
			edge_crossed.emit(true)
			accept_event()
			return
		if key.is_action("ui_up") and cursor <= 0:
			edge_crossed.emit(false)
			accept_event()
			return
	super(key)


## The menu acts on the selected text, or on the caret while editing: both
## stay. Without either it takes the cursor's line, as a right-click does.
func _select_for_menu(row: int) -> void:
	if not is_editing() and not has_selection() and not (changes != null and changes.is_extra(row)):
		super(row)


## Arrow keys, Page Up/Down, Home and End: whole lines (Shift extends from
## the line where it started).
func _move_cursor(row: int, extend: bool) -> void:
	_keyboard_caret = true
	_caret.restart()
	if changes != null:
		row = changes.stepped_over(cursor, row)
	if extend and _anchor >= 0:
		_select_lines(_anchor, row)
	else:
		_select_lines(row, row)
		_anchor = row
	scroll_to_row(row)


## Ctrl+A.
func _select_range(from: int, to: int, _keep: bool) -> void:
	if changes != null:
		select_all()
		return
	_select_lines(from, to)


func _update_h_range() -> void:
	var columns: int = 1 if side_by_side else number_columns
	var text_width: float = (content_width() - _lead_width()) / (2.0 if side_by_side else 1.0) - _gutter_width(columns)
	var total: float = _widest + _char_width * 4.0
	if block_count > 0 and not side_by_side and _ui_font != null:
		# A line's end scrolls clear of the side's tag at the right edge.
		total += maxf(_tag_width(_side_tag("ours")), _tag_width(_side_tag("theirs"))) + _padding
	_h_scroll.max_value = total
	_h_scroll.page = maxf(0.0, text_width)
	var shown: bool = total > text_width and row_count() > 0
	_h_scroll.offset_right = -_scroll_column_width()
	if shown != _h_scroll.visible:
		_h_scroll.visible = shown
		sideways_bar_toggled.emit(shown)


func _update_theme() -> void:
	_font = get_theme_font(&"font", DIFF_THEME_TYPE)
	_font_size = get_theme_font_size(&"font_size", DIFF_THEME_TYPE)
	_char_width = _font.get_char_size(ord("M"), _font_size).x
	_padding = float(get_theme_constant(&"padding", DIFF_THEME_TYPE))
	for color_name: StringName in [&"text_color", &"background", &"line_number_color", &"hunk_color", &"hunk_bg",
			&"added_bg", &"removed_bg", &"added_mark", &"removed_mark", &"changed_mark", &"gutter_bg", &"empty_bg",
			&"added_hl_bg", &"removed_hl_bg", &"moved_bg", &"moved_hl_bg", &"moved_mark", &"selection_bg", &"caret_color", &"expander_color",
			&"expander_hover_color", &"expander_hover_bg", &"base_bg", &"base_mark", &"ours_bg", &"ours_mark", &"theirs_bg", &"theirs_mark", &"block_button_bg",
			&"block_button_hover_bg", &"block_button_color", &"block_header_bg", &"block_header_color",
			&"block_icon_color", &"choice_flash", &"match_bg", &"match_current_bg", &"find_bg", &"find_current_bg"]:
		_colors[color_name] = get_theme_color(color_name, DIFF_THEME_TYPE)
	_ui_font = get_theme_font(&"font", &"Label")
	_ui_font_size = get_theme_font_size(&"header_font_size", DIFF_THEME_TYPE)
	for entry: Array in [[_button_box, &"block_button_bg"], [_button_hover_box, &"block_button_hover_bg"]]:
		var box: StyleBoxFlat = entry[0]
		box.bg_color = _colors[entry[1]]
		box.set_corner_radius_all(3)
	_picks.update_theme(self)
	_syntax = AppTheme.syntax_colors(self, DIFF_THEME_TYPE, Color.TRANSPARENT)
	_tables.clear()
	_update_h_range()
