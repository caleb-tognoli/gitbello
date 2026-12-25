class_name RepoTabCard
extends VBoxContainer
## A repo tab's tooltip card (UX.md Repo tabs): the repository's name and its
## path (wrapped past the theme's `path_width`), "Network folder" after a
## globe, "SSH host" after a server icon (docs/SSH.md) or "File watching
## unavailable" when the shown worktree is
## polled (ARCHITECTURE §3.6), then one row per worktree in
## the strip's order: the chip's label (the main worktree's branch after a
## home icon, else its folder) with its `StatusMarker`, the branch dimmed, and
## in a column after it the files with unsaved edits, then the operation in
## progress or the commits to push and pull in pills. At most `MAX_ROWS` rows, then how many more.

const THEME_TYPE: StringName = &"RepoTabCard"
const MAX_ROWS: int = 8

var _grid: GridContainer = GridContainer.new()
var _path: Label = null


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	theme_type_variation = THEME_TYPE


func _ready() -> void:
	# Breaks the path between folders past `path_width` (by hand: an
	# autowrapped label sizes the tooltip before it knows its width).
	var font: Font = _path.get_theme_font(&"font")
	var font_size: int = _path.get_theme_font_size(&"font_size")
	var limit: float = float(get_theme_constant(&"path_width", THEME_TYPE))
	var lines: PackedStringArray = PackedStringArray()
	var line: String = ""
	var part: String = ""
	for i: int in _path.text.length():
		var c: String = _path.text[i]
		part += c
		if c != "/" and c != "\\" and i < _path.text.length() - 1:
			continue
		if not line.is_empty() and font.get_string_size(line + part, HORIZONTAL_ALIGNMENT_LEFT, -1.0, font_size).x > limit:
			lines.append(line)
			line = ""
		line += part
		part = ""
	lines.append(line)
	_path.text = "\n".join(lines)


## The card of repository `title` at `path` with `worktrees`
## (`RepoSession.worktrees()` rows); `watch_mode` is the shown worktree's
## (`RepoSession.watch_mode()`).
static func build(title: String, path: String, worktrees: Array[Dictionary],
		watch_mode: String = "watched") -> RepoTabCard:
	var card: RepoTabCard = RepoTabCard.new()
	card._fill(title, path, worktrees, watch_mode)
	return card


## The card's line for a worktree's watch mode, "" when it is watched.
static func watch_note(watch_mode: String) -> String:
	match watch_mode:
		"remote":
			return "Network folder"
		"ssh":
			return "SSH host"
		"unavailable":
			return "File watching unavailable"
	return ""


## What the card shows, for tests: the title, the path, then a line per row
## (`label [marker] · branch · state`, state being the unsaved files, then
## the operation or `↑a ↓b`) and the "N more" line.
func texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for child: Node in get_children():
		if child is Label and child.name != "More":
			out.append((child as Label).text.replace("\n", ""))
		elif child.name == "Watch":
			out.append((child.get_node(^"Text") as Label).text)
	var cells: Array[Node] = _grid.get_children()
	for i: int in range(0, cells.size(), 3):
		var name_box: HBoxContainer = cells[i] as HBoxContainer
		var label: String = (name_box.get_node(^"Name") as Label).text
		var marker: Node = name_box.get_node_or_null(^"Marker")
		if marker != null and (marker as Control).visible:
			label += " [%s]" % String(marker.get_meta(&"marker"))
		var states: PackedStringArray = PackedStringArray()
		for node: Node in cells[i + 2].get_children():
			if node is Label:
				states.append((node as Label).text)
			elif node is SyncCounts:
				var counts: SyncCounts = node as SyncCounts
				var parts: PackedStringArray = PackedStringArray()
				if counts.ahead > 0:
					parts.append("↑%d" % counts.ahead)
				if counts.behind > 0:
					parts.append("↓%d" % counts.behind)
				states.append(" ".join(parts))
		out.append(" · ".join([label, (cells[i + 1] as Label).text, " ".join(states)]))
	for child: Node in get_children():
		if child is Label and child.name == "More":
			out.append((child as Label).text)
	return out


func _fill(title: String, path: String, worktrees: Array[Dictionary], watch_mode: String) -> void:
	add_child(_label(title, &"RepoTabCardTitle"))
	_path = _label(path, &"RepoTabCardDim")
	_path.name = "Path"
	add_child(_path)
	var note: String = watch_note(watch_mode)
	if not note.is_empty():
		var watch: HBoxContainer = HBoxContainer.new()
		watch.name = "Watch"
		watch.mouse_filter = Control.MOUSE_FILTER_IGNORE
		watch.theme_type_variation = &"RepoTabCardName"
		if watch_mode == "remote" or watch_mode == "ssh":
			var icon: TextureRect = TextureRect.new()
			icon.name = "Icon"
			icon.texture = AppTheme.icon(&"Globe" if watch_mode == "remote" else &"Server")
			icon.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
			icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
			watch.add_child(icon)
		var text: Label = _label(tr(note), &"RepoTabCardDim")
		text.name = "Text"
		watch.add_child(text)
		add_child(watch)
	_grid.columns = 3
	_grid.theme_type_variation = &"RepoTabCardGrid"
	_grid.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_grid)
	var ordered: Array[Dictionary] = WorktreeStrip._ordered(worktrees, path)
	for wt: Dictionary in ordered.slice(0, MAX_ROWS):
		_row(wt)
	if ordered.size() > MAX_ROWS:
		var more: Label = _label(tr("%d more") % (ordered.size() - MAX_ROWS), &"RepoTabCardDim")
		more.name = "More"
		add_child(more)


func _row(wt: Dictionary) -> void:
	var name_box: HBoxContainer = HBoxContainer.new()
	name_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	name_box.theme_type_variation = &"RepoTabCardName"
	var main: bool = bool(wt.get("is_main", false))
	var detached: bool = bool(wt.get("detached", false))
	var branch: String = String(wt.get("branch", ""))
	if main:
		var home: TextureRect = TextureRect.new()
		home.texture = AppTheme.icon(&"Home")
		home.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
		home.mouse_filter = Control.MOUSE_FILTER_IGNORE
		name_box.add_child(home)
	var name_text: String = String(wt.get("short_name", wt.get("name", "")))
	if main:
		name_text = ShortHash.of(String(wt.get("head", ""))) if detached else branch
	var name_label: Label = _label(name_text, &"RepoTabCardRowName")
	name_label.name = "Name"
	name_box.add_child(name_label)
	StatusMarker.make(StatusMarker.of_worktree(wt), name_box).name = "Marker"
	_grid.add_child(name_box)
	# The main worktree's label is its branch already.
	var branch_text: String = "" if main else (tr("detached %s") % ShortHash.of(String(wt.get("head", ""))) \
			if detached else branch)
	_grid.add_child(_label(branch_text, &"RepoTabCardDim"))
	var state: HBoxContainer = HBoxContainer.new()
	state.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var unsaved: String = StatusMarker.unsaved_text(wt)
	if not unsaved.is_empty():
		state.add_child(_label(unsaved, &"RepoTabCardDim"))
	var operation: String = String(wt.get("operation", ""))
	if not operation.is_empty():
		state.add_child(_label(tr(_operation_word(operation)), &"RepoTabCardOperation"))
	elif int(wt.get("ahead", 0)) > 0 or int(wt.get("behind", 0)) > 0:
		var counts: SyncCounts = SyncCounts.new()
		counts.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		counts.set_counts(int(wt.get("ahead", 0)), int(wt.get("behind", 0)))
		state.add_child(counts)
	_grid.add_child(state)


## The operation as a word: `merge` → "merging".
static func _operation_word(operation: String) -> String:
	match operation:
		"merge":
			return "merging"
		"rebase":
			return "rebasing"
		"cherry_pick":
			return "cherry-picking"
		"revert":
			return "reverting"
		"bisect":
			return "bisecting"
		"am":
			return "applying patches"
	return operation


static func _label(text: String, variation: StringName) -> Label:
	var label: Label = Label.new()
	label.text = text
	label.theme_type_variation = variation
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	return label
