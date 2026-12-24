class_name HomeWorktreesPopover
extends PopupPanel
## A repository's linked worktrees, opened from its card's third line (UX.md
## Home): a row each, those that need attention first, with the marker, the
## name, the branch when the name doesn't say it, and the changed files or
## that the folder is missing. A click or Enter opens the repository on it.

## Worktree `worktree` (a `Core.home_worktrees` entry) of `repo` was chosen.
signal chosen(repo: String, worktree: Dictionary)

const THEME_TYPE: StringName = &"Home"

## The repository listed.
var repo: String = ""

## The window's scale when it opened.
var _window_scale: float = 1.0
var _scroll: ScrollContainer = ScrollContainer.new()
var _rows: VBoxContainer = VBoxContainer.new()


func _ready() -> void:
	theme_type_variation = &"WorktreeListPanel"
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_scroll.follow_focus = true
	_rows.theme_type_variation = &"WorktreeListRows"
	_rows.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_scroll.add_child(_rows)
	add_child(_scroll)


## Opens under `anchor` with the linked worktrees of `repo_path`.
func open_below(anchor: Control, repo_path: String) -> void:
	repo = repo_path
	_window_scale = anchor.get_window().content_scale_factor
	fill()
	var corner: Vector2 = anchor.get_screen_transform() * Vector2(0.0, anchor.size.y)
	popup(Rect2i(Vector2i(corner), _wanted_size()))
	if _rows.get_child_count() > 0:
		LateFocus.grab(_rows.get_child(0) as Control)


## Shows the rows as last read (each worktree's status lands on its own),
## keeping the focused one.
func refresh() -> void:
	if not visible:
		return
	var focused: String = ""
	for row: Node in _rows.get_children():
		if (row as Control).has_focus():
			focused = String((row.get_meta(&"worktree") as Dictionary)["path"])
	fill()
	size = _wanted_size()
	for row: Node in _rows.get_children():
		if not focused.is_empty() and String((row.get_meta(&"worktree") as Dictionary)["path"]) == focused:
			LateFocus.grab(row as Control)


func fill() -> void:
	for child: Node in _rows.get_children():
		_rows.remove_child(child)
		child.queue_free()
	for worktree: Dictionary in Core.home_worktrees(repo):
		_add_row(worktree)
	var content: Vector2 = _rows.get_combined_minimum_size()
	var tallest: float = float(_rows.get_theme_constant(&"worktrees_height", THEME_TYPE))
	var bar: float = _scroll.get_v_scroll_bar().get_combined_minimum_size().x if content.y > tallest else 0.0
	_scroll.custom_minimum_size = Vector2(
			maxf(content.x, float(_rows.get_theme_constant(&"worktrees_width", THEME_TYPE))) + bar,
			minf(content.y, tallest))


func _wanted_size() -> Vector2i:
	var panel: Vector2 = get_theme_stylebox(&"panel").get_minimum_size()
	return Vector2i(((_scroll.custom_minimum_size + panel) * _window_scale).ceil())


func _add_row(worktree: Dictionary) -> void:
	var row: Button = Button.new()
	row.theme_type_variation = &"WorktreeListRow"
	row.focus_mode = Control.FOCUS_ALL
	row.tooltip_text = HomeCard.shown_path(String(worktree["path"]))
	row.set_meta(&"worktree", worktree)
	row.pressed.connect(func() -> void:
		hide()
		chosen.emit(repo, worktree))
	_rows.add_child(row)
	var line: HBoxContainer = HBoxContainer.new()
	line.theme_type_variation = &"WorktreeListLine"
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_child(line)
	var missing: bool = bool(worktree["missing"])
	var changed: int = int(worktree["changed"])
	var marker: StringName = StatusMarker.MISSING if missing \
			else StatusMarker.of_summary(bool(worktree["conflict"]), changed)
	if marker != &"":
		StatusMarker.make(marker, line)
	var shown: String = String(worktree["name"])
	_add_label(line, "Name", shown, &"")
	var branch: String = String(worktree["branch"])
	if branch.is_empty():
		branch = tr("detached")
	if branch != shown:
		_add_label(line, "Branch", branch, &"DimLabel")
	var space: Control = Control.new()
	space.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	space.mouse_filter = Control.MOUSE_FILTER_IGNORE
	line.add_child(space)
	if missing:
		_add_label(line, "Facts", tr("Folder missing"), &"DimLabel")
	elif changed > 0:
		_add_label(line, "Facts", tr("1 file") if changed == 1 else tr("%d files") % changed, &"DimLabel")
	# A button's children don't size it.
	var style: StyleBox = row.get_theme_stylebox(&"normal")
	line.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	line.offset_left = style.get_margin(SIDE_LEFT)
	line.offset_top = style.get_margin(SIDE_TOP)
	line.offset_right = -style.get_margin(SIDE_RIGHT)
	line.offset_bottom = -style.get_margin(SIDE_BOTTOM)
	row.custom_minimum_size = line.get_combined_minimum_size() + style.get_minimum_size()


func _add_label(line: HBoxContainer, node_name: String, text: String, variation: StringName) -> void:
	var label: Label = Label.new()
	label.name = node_name
	label.text = text
	label.theme_type_variation = variation
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	line.add_child(label)


## Each row's texts, for tests and screenshots.
func texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for row: Node in _rows.get_children():
		var parts: PackedStringArray = PackedStringArray()
		for label: Node in row.find_children("*", "Label", true, false):
			parts.append((label as Label).text)
		out.append(" · ".join(parts))
	return out


## Chooses row `index` as a click would (for tests).
func choose(index: int) -> void:
	(_rows.get_child(index) as Button).pressed.emit()
