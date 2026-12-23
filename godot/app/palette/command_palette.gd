class_name CommandPalette
extends PanelContainer
## Fuzzy search over actions plus dynamic entries (branches, tabs, recent
## repositories) and the repository's files (UX.md). Opened with Ctrl+K /
## Ctrl+Shift+P. Enter runs the selection, Escape or clicking elsewhere closes
## it. With no search text the recent picks come first, above a line; while
## searching they rank a little higher.

signal closed()

## Shorter forms of disabled reasons for the palette's narrow column; other
## reasons show as they are.
const DISABLED_HINTS: Dictionary[String, String] = {
	"No repository": "Open a repository",
	"No remote (Repository → Remotes…)": "Add a remote",
	"Finish the operation in progress first": "Finish current operation",
	"Loading the commit message": "Loading message",
	"Resolve conflicts first": "Resolve conflicts",
	"Reading the changes": "Reading changes",
}

## How many recent picks lead the list when there is no search text.
const RECENT_SHOWN: int = 6
## How many files a search lists at most.
const FILE_LIMIT: int = 8
## Score added to the newest recent pick while searching, one less for each
## older one: about half a word-start match, so it settles near ties.
const RECENT_BONUS: int = 6
## Score added to a command that has the search text as whole words: "shelve"
## finds "Shelve…" before "Shelves".
const WHOLE_WORD_BONUS: int = 2
## `Core.fuzzy_scores` for a candidate that does not match.
const NO_MATCH: int = -2147483648

## Extra entries from the shell: `{label, detail, run: Callable, key}`.
## `key` names the entry among the recent picks (`branch:<repo>:<name>`, …).
var dynamic_entries: Callable = Callable()
## The files matching a search: `func(query: String, limit: int) ->
## Array[Dictionary]`, entries with their `score` (comparable with
## `Core.fuzzy_scores`) and `key`.
var file_entries: Callable = Callable()
## The entries of recent file picks that still exist where the palette opens:
## `func(keys: PackedStringArray) -> Array[Dictionary]`, given the `file:` keys.
var recent_file_entries: Callable = Callable()
## The last row of a search, Search files for 'text': `func(query: String)
## -> Dictionary`, an entry, or `{}` where there is nothing to search.
var search_entry: Callable = Callable()

## Every entry: `{label, detail, run: Callable, key, ranks}`, `ranks` (when
## present) more texts a search ranks it on, beside its label.
var _entries: Array[Dictionary] = []
## Shown entries, parallel to the tree items.
var _visible: Array[Dictionary] = []
## The recent picks' keys, newest first (`Core.palette_recent`).
var _recent: PackedStringArray = PackedStringArray()
## How many rows at the top are recent picks (the line goes under them).
var _recent_rows: int = 0
## Whether Up or Down moved the selection since the search text changed: a
## refresh keeps it then, else it selects the best match again.
var _moved: bool = false
## Called with the picked file's path while the palette lists files only
## (`open_files`); invalid otherwise.
var _pick_file: Callable = Callable()

@onready var _query: LineEdit = %Query
@onready var _results: Tree = %Results


func _ready() -> void:
	hide()
	_query.placeholder_text = tr("Type a command, file or branch…")
	_results.set_column_expand(1, false)
	_query.text_changed.connect(func(_text: String) -> void:
		_moved = false
		_filter())
	_query.gui_input.connect(_on_query_input)
	_results.item_activated.connect(_on_result_activated)
	_results.draw.connect(_draw_recent_line)
	_results.gui_input.connect(func(event: InputEvent) -> void:
		var mouse: InputEventMouseButton = event as InputEventMouseButton
		if mouse != null and mouse.pressed:
			_query.grab_focus())


func open() -> void:
	_pick_file = Callable()
	_query.placeholder_text = tr("Type a command, file or branch…")
	_open()


## Opens listing the repository's files only (no commands); picking one
## calls `pick` with its path (File history's Choose file…).
func open_files(pick: Callable) -> void:
	_pick_file = pick
	_query.placeholder_text = tr("Type a file name…")
	_open()


## Whether the palette lists files only (`open_files`).
func is_picking_file() -> bool:
	return _pick_file.is_valid()


func _open() -> void:
	_moved = false
	_layout()
	_collect()
	_query.text = ""
	_filter()
	show()
	_query.grab_focus()


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_query.placeholder_text = tr("Type a file name…" if is_picking_file() else "Type a command, file or branch…")
		if visible:
			_collect()
			_filter()


## Size and position come from the theme (`CommandPalette` constants).
func _layout() -> void:
	var width: float = float(get_theme_constant(&"width", &"CommandPalette"))
	var height: float = float(get_theme_constant(&"height", &"CommandPalette"))
	var top: float = float(get_theme_constant(&"top", &"CommandPalette"))
	var parent_size: Vector2 = get_parent_area_size()
	width = minf(width, parent_size.x - 2.0 * top)
	offset_left = -width * 0.5
	offset_right = width * 0.5
	offset_top = top
	offset_bottom = top + minf(height, parent_size.y - 2.0 * top)


func close() -> void:
	if visible:
		hide()
		closed.emit()


## Entries currently listed, best match first (for tests).
func visible_labels() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for entry: Dictionary in _visible:
		out.append(String(entry["label"]))
	return out


## The shortcut hint (or other detail) of each listed entry, as
## `visible_labels` orders them (for tests).
func visible_details() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for entry: Dictionary in _visible:
		out.append(String(entry.get("detail", "")))
	return out


func set_query(text: String) -> void:
	_query.text = text
	_moved = false
	_filter()


## Lists the entries again for the same search text (the shell calls it when
## the files land), keeping the selected entry when Up or Down picked it and
## it is still listed, else selecting the best match.
func refresh() -> void:
	if not visible:
		return
	var selected: TreeItem = _results.get_selected()
	var key: String = ""
	if selected != null and _moved:
		key = String(_visible[selected.get_index()].get("key", ""))
	_filter()
	if key.is_empty():
		return
	for i: int in _visible.size():
		if String(_visible[i].get("key", "")) == key:
			var item: TreeItem = _results.get_root().get_child(i)
			if item.is_selectable(0):
				item.select(0)
			return


## The search text, without surrounding spaces.
func search_text() -> String:
	return _query.text.strip_edges()


## How many of the listed rows are recent picks (for tests).
func recent_rows() -> int:
	return _recent_rows


func run_selected() -> void:
	_run_selected()


func _collect() -> void:
	_entries.clear()
	_recent = Core.palette_recent()
	if is_picking_file():
		return
	for action: ActionRegistry.Action in Actions.listed():
		var id: StringName = action.id
		var label: String = action.label
		# A list's own key (Delete on a shelf) works only in that list.
		var detail: String = Actions.shortcut_label(id)
		if not action.list_key.is_empty() and Actions.shortcuts(id).is_empty():
			detail = ""
		# A command also ranks on its own label, so neither a category every
		# entry shares nor the count in "Discard 3 files…" pushes it below
		# shorter matches, and on its English texts in another language.
		var ranks: PackedStringArray = PackedStringArray([label])
		if action.english_label != label or action.english_category != action.category:
			ranks.append(action.english_label)
			ranks.append("%s: %s" % [action.english_category, action.english_label])
		if action.palette_dynamic and action.dynamic_label.is_valid():
			var now: String = String(action.dynamic_label.call())
			if not now.is_empty():
				label = tr(now)
				detail = ""
		_entries.append({
			"action": id,
			"key": "action:%s" % id,
			"label": "%s: %s" % [action.category, label],
			"detail": detail,
			"icon": Actions.icon(id),
			"run": func() -> void: Actions.run_action(id),
			"ranks": ranks,
		})
	if dynamic_entries.is_valid():
		for entry: Dictionary in dynamic_entries.call():
			_entries.append(entry)


## Where `key` is among the recent picks (0 for the newest), or -1.
func _recent_index(key: String) -> int:
	return -1 if key.is_empty() else _recent.find(key)


## With no search text: the recent picks that are available here, newest
## first, then every other available entry in order.
func _listed_without_search() -> Array[Dictionary]:
	var by_key: Dictionary[String, Dictionary] = {}
	for entry: Dictionary in _entries:
		var key: String = String(entry.get("key", ""))
		if not key.is_empty() and not by_key.has(key):
			by_key[key] = entry
	var files: Dictionary[String, Dictionary] = {}
	if recent_file_entries.is_valid():
		var file_keys: PackedStringArray = PackedStringArray()
		for key: String in _recent:
			if key.begins_with("file:"):
				file_keys.append(key)
		if not file_keys.is_empty():
			for entry: Dictionary in recent_file_entries.call(file_keys):
				files[String(entry["key"])] = entry
	var out: Array[Dictionary] = []
	var taken: Dictionary[String, bool] = {}
	for key: String in _recent:
		if out.size() >= RECENT_SHOWN:
			break
		var entry: Dictionary = by_key.get(key, files.get(key, {}))
		if entry.is_empty() or not _entry_enabled(entry):
			continue
		out.append(entry)
		taken[key] = true
	_recent_rows = out.size()
	for entry: Dictionary in _entries:
		if _entry_enabled(entry) and not taken.has(String(entry.get("key", ""))):
			out.append(entry)
	return out


## While searching: every matching entry and file, best score first (recent
## picks a little higher), ties in their listed order. An entry scores the
## best of its label and its `ranks`, a little more for whole words.
func _listed_for(query: String) -> Array[Dictionary]:
	var texts: PackedStringArray = PackedStringArray()
	var owners: PackedInt32Array = PackedInt32Array()
	for i: int in _entries.size():
		texts.append(String(_entries[i]["label"]))
		owners.append(i)
		for text: String in _entries[i].get("ranks", PackedStringArray()) as PackedStringArray:
			texts.append(text)
			owners.append(i)
	var best: PackedInt32Array = PackedInt32Array()
	best.resize(_entries.size())
	best.fill(NO_MATCH)
	var scores: PackedInt32Array = Core.fuzzy_scores(query, texts)
	for i: int in scores.size():
		if scores[i] != NO_MATCH:
			var bonus: int = WHOLE_WORD_BONUS if _has_words(texts[i], query) else 0
			best[owners[i]] = maxi(best[owners[i]], scores[i] + bonus)
	var matches: Array[Dictionary] = []
	var points: Array[int] = []
	for i: int in _entries.size():
		if best[i] != NO_MATCH:
			matches.append(_entries[i])
			points.append(best[i])
	if file_entries.is_valid():
		for entry: Dictionary in file_entries.call(query, FILE_LIMIT):
			matches.append(entry)
			points.append(int(entry["score"]))
	for i: int in matches.size():
		var at: int = _recent_index(String(matches[i].get("key", "")))
		if at >= 0 and at < RECENT_BONUS:
			points[i] += RECENT_BONUS - at
	var order: Array[int] = []
	for i: int in matches.size():
		order.append(i)
	order.sort_custom(func(a: int, b: int) -> bool:
		return points[a] > points[b] or (points[a] == points[b] and a < b))
	var out: Array[Dictionary] = []
	for i: int in order:
		out.append(matches[i])
	if search_entry.is_valid():
		var search: Dictionary = search_entry.call(query)
		if not search.is_empty():
			out.append(search)
	return out


## Whether `text` has `words` whole, in any case: no letter or digit goes on
## just before or after them.
static func _has_words(text: String, words: String) -> bool:
	var at: int = text.findn(words)
	while at >= 0:
		var end: int = at + words.length()
		if (at == 0 or not _in_word(text[at - 1])) and (end == text.length() or not _in_word(text[end])):
			return true
		at = text.findn(words, at + 1)
	return false


static func _in_word(character: String) -> bool:
	return character.to_lower() != character.to_upper() or character.is_valid_int()


func _filter() -> void:
	var query: String = _query.text.strip_edges()
	var searching: bool = not query.is_empty()
	_recent_rows = 0
	var listed: Array[Dictionary] = _listed_for(query) if searching else _listed_without_search()
	if is_picking_file():
		# Every file runs the pick, changed or not.
		var picks: Array[Dictionary] = []
		for entry: Dictionary in listed:
			if entry.has("path"):
				var pick: Dictionary = entry.duplicate()
				pick["run"] = _pick_file.bind(String(entry["path"]))
				picks.append(pick)
		listed = picks
	_visible.clear()
	_results.clear()
	_results.set_column_expand(1, searching)
	_results.set_column_clip_content(0, searching)
	_results.set_column_clip_content(1, searching)
	var root: TreeItem = _results.create_item()
	for entry: Dictionary in listed:
		var enabled: bool = _entry_enabled(entry)
		var detail: String = String(entry.get("detail", ""))
		var full_detail: String = detail
		if not enabled:
			full_detail = Actions.disabled_reason(StringName(entry["action"]))
			detail = full_detail.trim_suffix(".")
			for reason: String in DISABLED_HINTS:
				if tr(reason) == full_detail:
					detail = tr(DISABLED_HINTS[reason])
					break
			if detail.is_empty():
				detail = tr("Unavailable here")
		_visible.append(entry)
		var item: TreeItem = root.create_child()
		item.set_text(0, String(entry["label"]))
		item.set_icon(0, entry.get("icon") as Texture2D)
		if entry.has("icon_color"):
			item.set_icon_modulate(0, entry["icon_color"] as Color)
		item.set_text(1, detail)
		for column: int in 2:
			item.set_selectable(column, enabled)
			item.set_text_overrun_behavior(column, TextServer.OVERRUN_TRIM_ELLIPSIS)
			item.set_tooltip_text(column, "%s\n%s" % [entry["label"], full_detail if not full_detail.is_empty() else detail])
			if not enabled:
				item.set_custom_color(column, get_theme_color(&"font_color", &"DimLabel"))
		if not enabled:
			item.set_autowrap_mode(1, TextServer.AUTOWRAP_WORD_SMART)
			item.set_text_overrun_behavior(1, TextServer.OVERRUN_NO_TRIMMING)
			item.set_icon_modulate(0, get_theme_color(&"font_color", &"DimLabel"))
	var first: TreeItem = root.get_first_child()
	while first != null and not first.is_selectable(0):
		first = first.get_next()
	if first != null:
		first.select(0)
	_results.queue_redraw()


## The line under the recent picks, when other entries follow them.
func _draw_recent_line() -> void:
	var root: TreeItem = _results.get_root()
	if _recent_rows <= 0 or root == null or root.get_child_count() <= _recent_rows:
		return
	var rect: Rect2 = _results.get_item_area_rect(root.get_child(_recent_rows - 1))
	if rect.size.y <= 0.0:
		return
	var line: StyleBoxLine = get_theme_stylebox(&"separator", &"HSeparator") as StyleBoxLine
	var color: Color = line.color if line != null else get_theme_color(&"font_color", &"DimLabel")
	var y: float = rect.end.y
	_results.draw_line(Vector2(rect.position.x, y), Vector2(rect.end.x, y), color, 1.0)


func _entry_enabled(entry: Dictionary) -> bool:
	return not entry.has("action") or Actions.is_enabled(StringName(entry["action"]))


func _on_result_activated() -> void:
	var item: TreeItem = _results.get_item_at_position(_results.get_local_mouse_position())
	if item != null and item.is_selectable(0) and item == _results.get_selected():
		_run_selected()


func _run_selected() -> void:
	var item: TreeItem = _results.get_selected()
	if item == null:
		return
	var entry: Dictionary = _visible[item.get_index()]
	if not item.is_selectable(0) or not _entry_enabled(entry):
		_filter()
		return
	close()
	var key: String = String(entry.get("key", ""))
	if not key.is_empty():
		Core.record_palette_pick(key)
	(entry["run"] as Callable).call()


func _move_selection(step: int) -> void:
	var item: TreeItem = _results.get_selected()
	if item == null:
		return
	var next: TreeItem = item.get_next() if step > 0 else item.get_prev()
	while next != null and not next.is_selectable(0):
		next = next.get_next() if step > 0 else next.get_prev()
	if next != null:
		next.select(0)
		_results.scroll_to_item(next)
		_moved = true


func _on_query_input(event: InputEvent) -> void:
	var key: InputEventKey = event as InputEventKey
	if key == null or not key.pressed:
		return
	if key.is_action("ui_down"):
		_move_selection(1)
	elif key.is_action("ui_up"):
		_move_selection(-1)
	elif key.is_action("ui_cancel"):
		close()
	elif key.is_action("ui_text_submit") or key.is_action("ui_accept"):
		_run_selected()
	else:
		return
	_query.accept_event()


func _gui_input(event: InputEvent) -> void:
	if event is InputEventKey and event.is_action_pressed("ui_cancel"):
		close()
		accept_event()
