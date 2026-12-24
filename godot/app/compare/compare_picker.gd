class_name ComparePicker
extends PopupPanel
## Picks a version: a side of a comparison, File history's start, what Search
## reads (`VersionButton`). A filter, then Working copy (Compare's right side
## only; File history relabels that row Current branch, `working_label`), the
## local branches, remote branches, tags and recent commits, the current one
## added when it is not among them; branch names show their prefix muted
## (`BranchNameLayer`). The filter's text only picks among the rows, but a
## revision git knows (`HEAD~3`, a hash, `v1.2^`) lists its commit under
## Commit. Nothing matching lists nothing, and closing the picker then
## changes nothing. Enter takes the selected row; before git answered about
## the text, and with no row listed, it takes the commit once found. Sizes
## and colours are the `BranchPopover` theme's.

## A version was chosen: a branch's or tag's name (`full_names`: the whole
## one), a commit's hash, or the working copy when `working`.
signal side_chosen(spec: String, working: bool)

const THEME_TYPE: StringName = &"BranchPopover"
const TAGS: String = "refs/tags/"
const FILTER_FIELD: PackedScene = preload("res://ui/filter_field/filter_field.tscn")
## Recent commits listed (from the top of the history, or read for the
## picker while History has loaded none).
const RECENT_COMMITS: int = 20
## How long typing pauses before git is asked about the text (ms).
const LOOKUP_MSEC: int = 150

var session: RepoSession = null:
	set = set_session
## Whether branches and tags are chosen by their full names
## (`refs/heads/main`), which say what they are; else by their short ones.
var full_names: bool = false
## The working-copy row's label, icon and tooltip (keys).
var working_label: String = "Working copy"
var working_icon: StringName = &"FileList"
var working_tooltip: String = "Your files as they are now"

var _filter: FilterField = FILTER_FIELD.instantiate() as FilterField
var _tree: Tree = Tree.new()
## Draws the branch names, prefixes muted, over the tree.
var _names: BranchNameLayer = null
## Whether the working copy can be chosen (the right side only).
var _allow_working: bool = false
## The version shown when the picker opened, selected.
var _current: String = ""
var _scale: float = 1.0
## What the row chosen last names (`chosen_name`).
var _chosen_name: String = ""
## HEAD's newest commits read for the picker while History has none
## (`RepoSession.load_recent_commits`).
var _recent: Array[Dictionary] = []
## The commits git found since the picker opened, by the revision asked (`{}`
## for one it does not know).
var _found: Dictionary[String, Dictionary] = {}
## The revision asked about and its job (-1 while `_lookup_timer` waits).
var _asked: String = ""
var _lookup_job: int = -1
var _lookup_timer: Timer = Timer.new()
## Enter was pressed on `_asked` before git answered.
var _take_found: bool = false


func _ready() -> void:
	var box: VBoxContainer = VBoxContainer.new()
	add_child(box)
	_filter.placeholder = tr("Branch, tag or revision")
	_filter.changed.connect(_rebuild)
	_filter.submitted.connect(func(_backwards: bool) -> void: _submit())
	_filter.done.connect(func() -> void:
		_tree.grab_focus()
		_select_first())
	box.add_child(_filter)
	_tree.hide_root = true
	_tree.hide_folding = true
	_tree.select_mode = Tree.SELECT_ROW
	_tree.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_tree.item_activated.connect(func() -> void: _choose(_tree.get_selected()))
	_tree.gui_input.connect(_on_tree_input)
	box.add_child(_tree)
	_names = BranchNameLayer.new(_tree)
	_lookup_timer.one_shot = true
	_lookup_timer.wait_time = LOOKUP_MSEC / 1000.0
	_lookup_timer.timeout.connect(_ask_git)
	add_child(_lookup_timer)
	popup_hide.connect(_stop_lookup)


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_filter.placeholder = tr("Branch, tag or revision")
		_rebuild()


func set_session(value: RepoSession) -> void:
	if value == session:
		return
	if session != null and is_instance_valid(session):
		_stop_lookup()
		session.recent_commits_loaded.disconnect(_on_recent_loaded)
		session.revision_found.disconnect(_on_revision_found)
	session = value
	_recent = []
	_found.clear()
	if session != null:
		session.recent_commits_loaded.connect(_on_recent_loaded)
		session.revision_found.connect(_on_revision_found)


## Opens under `anchor` with an empty filter, `current` (as chosen; "" the
## working copy) selected. A commit's subject is `current_name`; without it
## git is asked.
func open_below(anchor: Control, allow_working: bool, current: String, current_name: String = "") -> void:
	_allow_working = allow_working
	_current = current
	_found.clear()
	if not current_name.is_empty() and current.length() >= 40 and current.is_valid_hex_number():
		_found[current] = {"hash": current, "subject": current_name, "author": ""}
	_filter.set_text("")
	_load_recent()
	_scale = anchor.get_window().content_scale_factor
	var at: Vector2 = anchor.get_screen_transform() * Vector2(0.0, anchor.size.y)
	popup(Rect2i(Vector2i(at), Vector2i(Vector2(get_theme_constant(&"width", THEME_TYPE),
			get_theme_constant(&"height", THEME_TYPE)) * _scale)))
	_filter.focus_text()


func set_filter(text: String) -> void:
	_filter.set_text(text)
	_rebuild()


## What the row chosen last names: a commit's subject, a ref's short name or
## the working-copy row's label.
func chosen_name() -> String:
	return _chosen_name


## The choosable rows' labels in order (for tests).
func row_labels() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	var root: TreeItem = _tree.get_root()
	if root == null:
		return out
	for section: TreeItem in root.get_children():
		if section.get_metadata(0) is Dictionary:
			out.append(section.get_text(0))
		for item: TreeItem in section.get_children():
			out.append(item.get_text(0))
	return out


## The selected row's label, or "" (for tests).
func selected_label() -> String:
	return _tree.get_selected().get_text(0) if _tree.get_selected() != null else ""


## Whether git was asked about a revision and has not answered (for tests).
func is_looking_up() -> bool:
	return not _asked.is_empty()


## Does what Enter in the filter does (for tests).
func choose_selected() -> void:
	_submit()


## Chooses the row labelled `label`, as a click does (for tests).
func choose_row(label: String) -> bool:
	for item: TreeItem in _rows():
		if item.get_text(0) == label:
			_choose(item)
			return true
	return false


func _rebuild() -> void:
	_tree.clear()
	_names.clear()
	_names.prefix_color = get_theme_color(&"prefix_color", THEME_TYPE)
	var root: TreeItem = _tree.create_item()
	if session == null or not session.is_ready():
		_look_up("")
		return
	var query: String = _filter.text().strip_edges()
	var lower: String = query.to_lower()
	var matches: Callable = func(text: String) -> bool: return lower.is_empty() or text.to_lower().contains(lower)
	if _allow_working and matches.call(tr(working_label)):
		_add(root, tr(working_label), working_icon, {"spec": "", "working": true, "name": tr(working_label)},
				tr(working_tooltip))
	var local: Array[Dictionary] = []
	var remote: Array[Dictionary] = []
	for ref: Dictionary in session.branch_refs():
		if matches.call(String(ref["short_name"])) or String(ref["name"]) == query:
			(local if String(ref["kind"]) == "branch" else remote).append(ref)
	# A ref's own name needs no commit of its own.
	var is_ref: Callable = func(rev: String) -> bool:
		return session.branch_refs().any(func(ref: Dictionary) -> bool:
				return rev in [String(ref["short_name"]), String(ref["name"])]) \
				or session.tags().any(func(tag: Dictionary) -> bool:
				return rev in [String(tag["name"]), TAGS + String(tag["name"])])
	for entry: Array in [["Branches", local, &"GitBranch"], ["Remote branches", remote, &"GitRemote"]]:
		var refs: Array[Dictionary] = entry[1]
		if refs.is_empty():
			continue
		var section: TreeItem = _section(root, entry[0])
		for ref: Dictionary in refs:
			var short: String = String(ref["short_name"])
			var item: TreeItem = _add(section, short, entry[2], _ref_side(short, String(ref["name"])),
					String(ref["name"]))
			_names.add(item)
			if bool(ref["is_head"]):
				item.set_icon(0, AppTheme.icon(&"StatusSuccess"))
				item.set_icon_modulate(0, get_theme_color(&"head_color", THEME_TYPE))
	var tags: Array[Dictionary] = []
	for tag: Dictionary in session.tags():
		if matches.call(String(tag["name"])) or TAGS + String(tag["name"]) == query:
			tags.append(tag)
	if not tags.is_empty():
		var section: TreeItem = _section(root, "Tags")
		for tag: Dictionary in tags:
			_add(section, String(tag["name"]), &"GitTag",
					_ref_side(String(tag["name"]), TAGS + String(tag["name"])), String(tag["commit"]))
	var commits: Array[Dictionary] = []
	var recent: Array[Dictionary] = session.graph_rows(0, RECENT_COMMITS)
	if recent.is_empty():
		recent = _recent
	recent = recent.duplicate()
	var current: Dictionary = _found.get(_current, {})
	if not current.is_empty() and not is_ref.call(_current) and not _lists(recent, String(current["hash"])):
		recent.push_front(current)
	for row: Dictionary in recent:
		var oid: String = String(row["hash"])
		if matches.call(String(row["subject"])) or (not lower.is_empty() and oid.begins_with(lower)):
			commits.append(row)
	if not commits.is_empty():
		var section: TreeItem = _section(root, "Recent commits")
		for row: Dictionary in commits:
			_add_commit(section, row, "")
	var typed: Dictionary = {} if query.is_empty() or is_ref.call(query) else _found.get(query, {})
	var known: bool = _lists(commits, String(typed.get("hash", "")))
	if not typed.is_empty() and not known:
		_add_commit(_section(root, "Commit"), typed, ShortHash.of(String(typed["hash"])))
	_select_current()
	if known:
		_select_spec(String(typed["hash"]))
	if query.is_empty():
		_look_up("" if _current.is_empty() or is_ref.call(_current) else _current)
	else:
		_look_up("" if is_ref.call(query) else query)


func _ref_side(short: String, full: String) -> Dictionary:
	return {"spec": full if full_names else short, "working": false, "name": short, "ref": full}


## A commit's row: its subject, after it `note` (the typed one's hash).
func _add_commit(section: TreeItem, row: Dictionary, note: String) -> void:
	var subject: String = String(row["subject"])
	var oid: String = String(row["hash"])
	if subject.is_empty():
		subject = ShortHash.of(oid)
	var lines: PackedStringArray = PackedStringArray([subject])
	for fact: String in [String(row["author"]), ShortHash.of(oid)]:
		if not fact.is_empty():
			lines.append(fact)
	_add(section, subject + ("  " + note if not note.is_empty() and note != subject else ""), &"GitCommit",
			{"spec": oid, "working": false, "name": subject}, "\n".join(lines))


static func _lists(commits: Array[Dictionary], oid: String) -> bool:
	return commits.any(func(row: Dictionary) -> bool: return String(row["hash"]) == oid)


# --- Revisions ------------------------------------------------------------------

## Asks git which commit `rev` names, unless it is known or asked already;
## "" asks nothing. What is typed waits for a pause.
func _look_up(rev: String) -> void:
	if rev == _asked:
		return
	_stop_lookup()
	if rev.is_empty() or _found.has(rev):
		return
	_asked = rev
	if _filter.text().is_empty():
		_ask_git()
	else:
		_lookup_timer.start()


func _ask_git() -> void:
	_lookup_timer.stop()
	if session != null and _lookup_job < 0 and not _asked.is_empty():
		_lookup_job = session.find_revision(_asked)


## Forgets the revision asked about, and an Enter waiting for it.
func _stop_lookup() -> void:
	_lookup_timer.stop()
	if _lookup_job >= 0 and session != null and is_instance_valid(session):
		session.cancel_job(_lookup_job)
	_lookup_job = -1
	_asked = ""
	_take_found = false


func _on_revision_found(job: int, commit: Dictionary, error: Dictionary) -> void:
	if job != _lookup_job or not visible:
		return
	var rev: String = _asked
	var take: bool = _take_found
	_lookup_job = -1
	_take_found = false
	# A git that failed has not said the revision is unknown: it is asked
	# again when the text changes back.
	if not error.is_empty():
		return
	_found[rev] = commit.duplicate()
	_asked = ""
	if commit.is_empty():
		return
	_rebuild_keeping_selection()
	if take:
		_select_spec(String(commit["hash"]))
		_choose(_tree.get_selected())


## Enter in the filter: the selected row, or the commit the text names once
## git answered.
func _submit() -> void:
	if _tree.get_selected() != null:
		_choose(_tree.get_selected())
	elif not _asked.is_empty():
		_take_found = true
		_ask_git()


## Reads HEAD's newest commits when History has not loaded its own (a tab
## where it was never shown); the rows fill in when they arrive.
func _load_recent() -> void:
	if session == null or not session.is_ready() or session.graph_row_count() > 0:
		return
	session.load_recent_commits(RECENT_COMMITS)


func _on_recent_loaded(commits: Array) -> void:
	_recent = []
	for row: Variant in commits:
		_recent.append(row as Dictionary)
	if visible:
		_rebuild_keeping_selection()


## Rebuilds the rows as more arrive: a row the user moved to stays selected.
func _rebuild_keeping_selection() -> void:
	var rows: Array[TreeItem] = _rows()
	var selected: TreeItem = _tree.get_selected()
	var moved: bool = selected != null and selected != rows[0]
	var kept: String = String((selected.get_metadata(0) as Dictionary)["spec"]) if moved else ""
	_rebuild()
	if moved:
		_select_spec(kept)


## Selects the row that chooses `spec`, when listed.
func _select_spec(spec: String) -> void:
	for item: TreeItem in _rows():
		if String((item.get_metadata(0) as Dictionary)["spec"]) == spec:
			item.select(0)
			_tree.scroll_to_item(item)
			return


func _section(parent: TreeItem, text: String) -> TreeItem:
	var item: TreeItem = _tree.create_item(parent)
	item.set_text(0, tr(text))
	item.set_selectable(0, false)
	item.set_custom_color(0, get_theme_color(&"section_color", THEME_TYPE))
	return item


func _add(parent: TreeItem, text: String, icon: StringName, side: Dictionary, tooltip: String) -> TreeItem:
	var item: TreeItem = _tree.create_item(parent)
	item.set_text(0, text)
	item.set_icon(0, AppTheme.icon(icon))
	item.set_icon_modulate(0, get_theme_color(&"icon_color", THEME_TYPE))
	item.set_metadata(0, side)
	item.set_tooltip_text(0, tooltip)
	return item


## Selects the version the picker opened on when listed (and no filter is
## typed), else the first row.
func _select_current() -> void:
	if _filter.text().strip_edges().is_empty():
		var oid: String = String((_found.get(_current, {}) as Dictionary).get("hash", _current))
		for item: TreeItem in _rows():
			var side: Dictionary = item.get_metadata(0)
			if (bool(side["working"]) and _current.is_empty() and _allow_working) or \
					(not _current.is_empty() and (String(side["spec"]) in [_current, oid] or side.get("ref") == _current)):
				item.select(0)
				_tree.scroll_to_item(item)
				return
	_select_first()


func _select_first() -> void:
	var rows: Array[TreeItem] = _rows()
	if not rows.is_empty():
		rows[0].select(0)
		_tree.scroll_to_item(rows[0])


## Choosable rows in order.
func _rows() -> Array[TreeItem]:
	var out: Array[TreeItem] = []
	var root: TreeItem = _tree.get_root()
	if root == null:
		return out
	for child: TreeItem in root.get_children():
		if child.get_metadata(0) is Dictionary:
			out.append(child)
		for item: TreeItem in child.get_children():
			out.append(item)
	return out


func _choose(item: TreeItem) -> void:
	if item == null or not item.get_metadata(0) is Dictionary:
		return
	var side: Dictionary = item.get_metadata(0)
	_chosen_name = String(side.get("name", side["spec"]))
	hide()
	side_chosen.emit(String(side["spec"]), bool(side["working"]))


## A click chooses the row it was released over; Up on the first row goes
## back to the filter.
func _on_tree_input(event: InputEvent) -> void:
	var button: InputEventMouseButton = event as InputEventMouseButton
	if button != null and button.button_index == MOUSE_BUTTON_LEFT and not button.pressed:
		var at: TreeItem = _tree.get_item_at_position(button.position)
		if at != null and at == _tree.get_selected():
			_choose(at)
		return
	var rows: Array[TreeItem] = _rows()
	if event.is_action_pressed("ui_up", false, true) and not rows.is_empty() and _tree.get_selected() == rows[0]:
		_filter.focus_text()
		_tree.accept_event()
