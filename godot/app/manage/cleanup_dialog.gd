class_name CleanupDialog
extends ManageWindow
## Repository → Clean up… (docs/CLEANUP.md): what is left over from finished
## work, in sections: finished branches with their worktree, remote branch
## and shelves, idle worktrees, missing ones, and shelves of deleted branches
## or old ones. Each row's parts are chips (`CleanupLine`) that click on and
## off (`CleanupParts`); what nobody can miss starts on.
##
## Delete, after the filter, deletes what is on among the rows shown, counts
## those rows and adds up their folders' sizes as they are measured. It
## closes the window; the question about local changes, the progress and
## Undo are RepoOps' (`clean_up`).

const SCAN_LABEL: String = "check clean up"
const SECTIONS: Dictionary[String, String] = {
	"finished": "Finished",
	"idle": "Idle worktrees",
	"missing": "Missing worktrees",
	"shelves": "Shelves",
}

var _ops: RepoOps = null
var _session: RepoSession = null
## `RepoSession.cleanup_rows`, their `on` as the user left it.
var _rows: Array[Dictionary] = []
## The rows the filter lets through.
var _shown: Array[Dictionary] = []
var _sizes: Dictionary = {}
var _loading: bool = false
var _failed: bool = false
var _scroll: ScrollContainer = ScrollContainer.new()
var _box: VBoxContainer = VBoxContainer.new()
var _spinner: LoadingIndicator = LoadingIndicator.new()
var _lines: Array[CleanupLine] = []
## Each line's rows: a section's all, a row's own.
var _line_rows: Array[Array] = []


func _ready() -> void:
	super()
	title = tr("Clean up")
	list().hide()
	var remove: Button = add_tool("delete", "Delete", null)
	remove.theme_type_variation = &"DangerButton"
	_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	# Not DISABLED: the longest name would set how narrow the window gets.
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER
	_scroll.resized.connect(_fit_lines)
	_scroll.follow_focus = true
	_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_box.theme_type_variation = &"CleanupList"
	_scroll.add_child(_box)
	list().add_sibling(_scroll)
	# Over the window's content: the list is empty (and hidden) meanwhile.
	var over: Control = Control.new()
	over.size_flags_vertical = Control.SIZE_EXPAND_FILL
	over.mouse_filter = Control.MOUSE_FILTER_IGNORE
	over.name = "Loading"
	over.hide()
	_scroll.add_sibling(over)
	over.add_child(_spinner)
	filter_field().done.connect(_focus_line.bind(0))
	visibility_changed.connect(func() -> void:
		if not visible:
			_close())


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		title = tr("Clean up")


## Looks for what can go in `ops`' repository and shows it.
func open(ops: RepoOps) -> void:
	_close()
	_ops = ops
	_session = ops.session
	_session.cleanup_loaded.connect(_on_loaded)
	_session.cleanup_sized.connect(_on_sized)
	_session.job_finished.connect(_on_job_finished)
	filter_field().set_text("")
	_reload()
	popup_window()


## The lines shown (`CleanupLine.text`), for tests and the visual script.
func texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for line: CleanupLine in _lines:
		out.append(line.text())
	return out


## The line whose text contains `part`, or null (for tests and the visual
## script).
func line_with(part: String) -> CleanupLine:
	for line: CleanupLine in _lines:
		if line.text().contains(part):
			return line
	return null


## Whether the scan is running (for tests and the visual script).
func is_loading() -> bool:
	return _loading


func _reload() -> void:
	_failed = false
	_rows.clear()
	_sizes.clear()
	_loading = _session.load_cleanup() >= 0
	_rebuild()


## Stops looking and following the session.
func _close() -> void:
	if _session == null or not is_instance_valid(_session):
		_session = null
		return
	_session.stop_cleanup()
	_session.cleanup_loaded.disconnect(_on_loaded)
	_session.cleanup_sized.disconnect(_on_sized)
	_session.job_finished.disconnect(_on_job_finished)
	_session = null


func _on_loaded() -> void:
	_loading = false
	_rows = _session.cleanup_rows()
	_rebuild()


func _on_job_finished(_job: int, label: String, ok: bool, _error: Dictionary) -> void:
	if label == SCAN_LABEL and not ok:
		_loading = false
		_failed = true
		_rebuild()


func _on_sized() -> void:
	_sizes = _session.cleanup_sizes()
	for i: int in _lines.size():
		if not _lines[i].chips().is_empty():
			_show_sizes(i)
	_fit_lines()
	_show_total()


func _rebuild() -> void:
	if _session == null:
		return
	var query: String = filter_field().text().strip_edges().to_lower()
	_shown = _rows.filter(func(row: Dictionary) -> bool: return CleanupParts.matches(row, query))
	for child: Node in _box.get_children():
		_box.remove_child(child)
		child.queue_free()
	_lines.clear()
	_line_rows.clear()
	for section: String in SECTIONS:
		var of_rows: Array[Dictionary] = _shown.filter(func(row: Dictionary) -> bool:
			return String(row["section"]) == section)
		if of_rows.is_empty():
			continue
		var header: CleanupLine = CleanupLine.new()
		_add_line(header, of_rows)
		header.setup_section(tr(SECTIONS[section]), of_rows.size())
		for row: Dictionary in of_rows:
			var line: CleanupLine = CleanupLine.new()
			_add_line(line, [row])
			_fill(line, row)
	for i: int in _lines.size():
		if not _lines[i].chips().is_empty():
			_show_sizes(i)
	_fit_lines()
	_update_states()
	_show_state()


func _add_line(line: CleanupLine, of_rows: Array[Dictionary]) -> void:
	var index: int = _lines.size()
	_lines.append(line)
	_line_rows.append(of_rows)
	_box.add_child(line)
	line.box_toggled.connect(func(include: bool) -> void:
		for row: Dictionary in of_rows:
			CleanupParts.set_all(row, include)
		_update_states())
	line.chip_toggled.connect(func(chip: int) -> void:
		CleanupParts.toggle(of_rows[0], chip)
		_update_states())
	line.move_requested.connect(func(step: int) -> void: _focus_line(index + step))


## The rows, the spinner while looking, or why there are none.
func _show_state() -> void:
	var none: bool = _shown.is_empty()
	_scroll.visible = not none
	(_spinner.get_parent() as Control).visible = _loading
	if _loading:
		_spinner.show_loading(true, tr("Looking for finished work…"))
	else:
		_spinner.hide_loading()
	empty_state().visible = none and not _loading
	if not empty_state().visible:
		return
	if _failed:
		empty_state().show_compact(&"StatusWarning", "Could not check", "Try again", _reload, &"Reload")
	elif _rows.is_empty():
		empty_state().show_compact(&"Clear", "Nothing to clean up")
	else:
		empty_state().show_no_match(func() -> void:
			filter_field().set_text("")
			_rebuild())


## Brings every box and chip, and Delete, in line with the rows.
func _update_states() -> void:
	for i: int in _lines.size():
		var of_rows: Array[Dictionary] = []
		of_rows.assign(_line_rows[i])
		_lines[i].box.state = CleanupParts.state(of_rows)
		var chips: Array[CleanupChip] = _lines[i].chips()
		if chips.is_empty():
			continue
		var parts: Array[Dictionary] = CleanupParts.of(of_rows[0])
		for at: int in chips.size():
			chips[at].on = bool(parts[at]["part"]["on"])
	_show_total()


## Delete's count and the size of the folders it deletes, as far as known.
func _show_total() -> void:
	var pick: Dictionary = CleanupParts.picked(_shown)
	var count: int = int(pick["rows"])
	var bytes: int = 0
	for path: String in PackedStringArray(pick["folders"]):
		bytes += int(_sizes.get(path, 0))
	var text: String = tr("Delete %d") % count if count > 0 else tr("Delete")
	if bytes > 0:
		text += " · " + String.humanize_size(bytes)
	var button: Button = tool_button("delete")
	button.text = text
	button.disabled = count == 0


## Keeps every chip within the list, beside its scroll bar.
func _fit_lines() -> void:
	var width: float = _scroll.size.x - _scroll.get_v_scroll_bar().get_combined_minimum_size().x
	for line: CleanupLine in _lines:
		line.fit(width)


func _show_sizes(index: int) -> void:
	var parts: Array[Dictionary] = CleanupParts.of(_line_rows[index][0])
	var chips: Array[CleanupChip] = _lines[index].chips()
	for at: int in chips.size():
		if String(parts[at]["kind"]) == "folder":
			var bytes: int = int(_sizes.get(String(parts[at]["part"]["path"]), 0))
			chips[at].set_note(String.humanize_size(bytes) if bytes > 0 else "")


func _fill(line: CleanupLine, row: Dictionary) -> void:
	var chips: Array[CleanupChip] = []
	for entry: Dictionary in CleanupParts.of(row):
		chips.append(_chip(entry))
	var base: String = _ops.base_branch()
	var why: String = String(row["why"])
	var since: int = int(row["since"])
	var age: String = _age(since) if since > 0 else ""
	var reason: String = ""
	var tooltip: String = ""
	match why:
		"merged":
			reason = tr("merged")
			tooltip = tr("Merged into %s") % base
		"squashed":
			reason = tr("squash-merged")
			tooltip = tr("Its changes are in %s, squashed into one commit") % base
		"upstream_gone":
			reason = tr("upstream gone")
			tooltip = tr("Its remote branch was deleted")
		"idle":
			reason = age
			tooltip = tr("Last used %s") % RelativeDate.exact(since, RelativeDate.local_offset())
		"detached":
			reason = _joined(tr("detached"), age)
			tooltip = tr("On no branch, with every commit on one")
		"missing":
			reason = tr("folder gone")
		"branch_gone":
			reason = _joined(tr("branch gone"), age)
			tooltip = tr("Branch deleted")
		"old":
			reason = age
			tooltip = tr("Older than three months")
	line.setup_row(chips, reason, "success" if why in ["merged", "squashed"] else "muted", tooltip)


func _chip(entry: Dictionary) -> CleanupChip:
	var part: Dictionary = entry["part"]
	var kind: String = String(entry["kind"])
	var shown: String = CleanupParts.name_of(entry)
	var note: String = ""
	var warning: String = ""
	var lines: PackedStringArray = PackedStringArray([shown])
	match kind:
		"branch":
			var missing: int = int(part["not_in_base"])
			if missing > 0:
				warning = tr("%d not in %s") % [missing, _ops.base_branch()]
				lines.append(tr("Commits whose changes %s does not have") % _ops.base_branch())
		"folder":
			lines[0] = String(part["path"])
			var changed: int = int(part["changed"])
			var facts: PackedStringArray = PackedStringArray()
			if changed > 0:
				facts.append(tr("%d changed") % changed)
				lines.append(tr("1 changed file") if changed == 1 else tr("%d changed files") % changed)
			if int(part["conflicts"]) > 0:
				lines.append(tr("Conflicts: can't be shelved"))
			if bool(part["locked"]):
				facts.append(tr("locked"))
				lines.append(tr("Locked"))
			warning = " · ".join(facts)
		"remote":
			var extra: int = int(part["extra"])
			if extra > 0:
				warning = tr("1 more commit") if extra == 1 else tr("%d more commits") % extra
				lines.append(tr("Commits the local branch does not have"))
		"shelf":
			var files: int = int(part["files"])
			note = tr("1 file") if files == 1 else tr("%d files") % files
			if bool(part["auto"]):
				lines.append(tr("Shelved automatically"))
	var chip: CleanupChip = CleanupChip.new()
	chip.setup(kind, shown, note, warning, "\n".join(lines))
	return chip


static func _joined(what: String, age: String) -> String:
	return what if age.is_empty() else "%s · %s" % [what, age]


## How long ago `since` was, in words: "3 days", "5 weeks", "4 months".
static func _age(since: int) -> String:
	var days: int = maxi(1, floori((Time.get_unix_time_from_system() - since) / 86400.0))
	if days < 14:
		return String(TranslationServer.translate("1 day")) if days == 1 \
				else String(TranslationServer.translate("%d days")) % days
	if days < 60:
		return String(TranslationServer.translate("%d weeks")) % floori(days / 7.0)
	if days < 730:
		return String(TranslationServer.translate("%d months")) % floori(days / 30.0)
	return String(TranslationServer.translate("%d years")) % floori(days / 365.0)


func _focus_line(index: int) -> void:
	if index < 0:
		filter_field().focus_text()
	elif index < _lines.size():
		_lines[index].grab_focus()


func _size_type() -> StringName:
	return &"CleanupDialog"


func _tool_pressed(id: String) -> void:
	if id == "delete":
		_ops.clean_up(CleanupParts.picked(_shown), hide)
