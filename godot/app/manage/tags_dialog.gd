class_name TagsDialog
extends ManageWindow
## Repository → Tags… (UX.md): the tags, newest first, each with its message
## or commit subject, its age and a chip saying whether the default remote has
## it (pushed, local, differs), and the tags only the remote has, muted, with
## the remote's chip. A filter (name, message, tagger) with a Show segment;
## right-click or a row's ⋯ opens its menu (`Menus.tag_window`, run through
## the registry with the row as the menu's target, `RepoTab.ref_scope`);
## Enter or a double-click shows the tag in History and closes the window;
## Delete asks to delete it. After the filter: New (a tag on HEAD) and, while
## tags are only here, Push with their count (Push all tags…).
##
## The rows reload (`RepoSession.load_tags`) when the refs change and when a
## job that changes what the remote has finishes (`RELOAD_LABELS`), keeping
## the filter, the Show value and the selection. The forms are RepoOps'.

## Jobs after which the rows read again: what the remote has changed (fetches,
## pushes, deletes on the remote) without the local refs changing.
const RELOAD_LABELS: PackedStringArray = ["fetch", "auto-fetch", "push", "push tag", "push tags",
	"fetch tag", "delete remote tag", "read saved remote tags"]
## The tooltip shows at most this many lines of a message's body.
const BODY_LINES: int = 8
const SHOW_CHOICES: Array[Dictionary] = [
	{"id": "all", "label": "All"},
	{"id": "local", "label": "Not pushed", "tooltip": "Tags the remote doesn't have"},
	{"id": "remote", "label": "Only on remote", "tooltip": "Tags only the remote has"},
]

var _ops: RepoOps = null
var _session: RepoSession = null
## The repository tab whose tags show: the menus' target is set on it.
var _page: RepoTab = null
var _popover: OptionsPopover = null
var _row_menu: ActionMenu = ActionMenu.new()
## The count of local-only tags on Push.
var _push_badge: CountBadge = CountBadge.new()
## `RepoSession.tag_rows` as last read (on open and `tags_loaded`): the
## filter and Show work on these without asking again.
var _tags: Array[Dictionary] = []
## Tag name -> its row in `_tags`.
var _rows_by_name: Dictionary[String, Dictionary] = {}


func _ready() -> void:
	super()
	title = tr("Tags")
	_popover = filter_field().add_options()
	_popover.add_section("Filter", &"", &"Filter")
	_popover.add_segmented("show", "Show", SHOW_CHOICES, "all", "all", true)
	add_tool("new", "New (tag)", AppTheme.icon(&"Add"), "New tag…")
	add_tool("push_all", "Push", AppTheme.icon(&"GitPush"), "Push all tags…").add_child(_push_badge)
	add_child(_row_menu)


## Shows the tags of `ops`' repository, open in `page`. The filter and Show
## stay as they were for the next open.
func open(ops: RepoOps, page: RepoTab) -> void:
	if _session != null and _session.tags_loaded.is_connected(_on_tags_loaded):
		_session.tags_loaded.disconnect(_on_tags_loaded)
		_session.refs_changed.disconnect(_reload)
		_session.job_finished.disconnect(_on_job_finished)
	_ops = ops
	_page = page
	_session = ops.session
	_session.tags_loaded.connect(_on_tags_loaded)
	_session.refs_changed.connect(_reload)
	_session.job_finished.connect(_on_job_finished)
	_on_tags_loaded()
	_session.load_tags()
	popup_window()


## The session shown (for tests).
func session() -> RepoSession:
	return _session


## The row menu (for tests and the visual script).
func menu() -> ActionMenu:
	return _row_menu


## Shows `name`'s menu at screen position `at` (for tests and the visual
## script); false when no row has that name.
func show_menu_of(tag_name: String, at: Vector2) -> bool:
	var index: int = list().index_of(tag_name)
	if index < 0:
		return false
	list().select_only(index)
	_menu(index, at)
	return true


## Sets the Show segment to `value` (all, local, remote) and rebuilds the
## rows (for tests and the visual script).
func set_show(value: String) -> void:
	_popover.set_value("show", value)
	filter_field().refresh_options()
	_rebuild()


func _on_tags_loaded() -> void:
	_tags = _session.tag_rows()
	_rows_by_name.clear()
	for tag: Dictionary in _tags:
		_rows_by_name[String(tag["name"])] = tag
	_rebuild()


func _reload() -> void:
	if visible:
		_session.load_tags()


func _on_job_finished(_job: int, label: String, _ok: bool, _error: Dictionary) -> void:
	if visible and label in RELOAD_LABELS:
		_session.load_tags()


func _show_value() -> String:
	return String(_popover.value("show")) if _popover != null else "all"


func _rebuild() -> void:
	if _session == null:
		return
	var remote: String = _session.default_remote()
	var known: bool = not remote.is_empty() and _session.remote_tags_known()
	filter_field().options_button().visible = not remote.is_empty()
	if not remote.is_empty() and not known:
		set_hint(tr("Not fetched yet"), tr("Fetch"), func() -> void: _ops.fetch(), AppTheme.icon(&"GitFetch"))
	else:
		set_hint("")
	var local_only: int = _session.local_only_tags().size() if known else 0
	_push_badge.count = local_only
	tool_button("push_all").visible = local_only > 0
	tool_button("new").disabled = String(_session.status().get("oid", "")).is_empty()
	var shown: String = _show_value() if not remote.is_empty() else "all"
	var query: String = filter_field().text().strip_edges().to_lower()
	var now: int = int(Time.get_unix_time_from_system())
	var out: Array[Dictionary] = []
	for tag: Dictionary in _tags:
		var state: String = String(tag["state"])
		if shown == "local" and state != "local" or shown == "remote" and state != "remote":
			continue
		if not query.is_empty() and not _matches(tag, query):
			continue
		out.append(_row_of(tag, remote, now))
	show_rows(out, not _tags.is_empty())


## Whether `tag` matches the filter `query` (lower case): its name, message or
## subject, or tagger.
static func _matches(tag: Dictionary, query: String) -> bool:
	for field: String in ["name", "subject", "tagger"]:
		if String(tag[field]).to_lower().contains(query):
			return true
	return false


func _row_of(tag: Dictionary, remote: String, now: int) -> Dictionary:
	var state: String = String(tag["state"])
	var time: int = int(tag["time"])
	var subject: String = String(tag["subject"])
	var remote_only: bool = state == "remote"
	var text: String = subject if not subject.is_empty() else ShortHash.of(String(tag["commit"]))
	var chip: Dictionary = {}
	match state:
		"pushed":
			chip = {"text": tr("pushed"), "tone": &"success"}
		"local":
			chip = {"text": tr("local"), "tone": &"neutral"}
		"differs":
			chip = {"text": tr("differs"), "tone": &"warning"}
		"remote":
			chip = {"text": remote, "tone": &"neutral", "icon": &"GitRemote"}
	return {"key": String(tag["name"]), "icon": &"GitTag", "name": String(tag["name"]), "text": text,
		"age": RelativeDate.short(time, now) if time > 0 else "", "muted": remote_only, "chip": chip}


func _show_empty(state: EmptyState) -> void:
	# Text only: New is on the toolbar.
	state.show_compact(&"GitTag", "No tags yet")


func _tooltip(row: int) -> String:
	var tag: Dictionary = _rows_by_name.get(list().row(row).get("key", ""), {})
	if tag.is_empty():
		return ""
	var tag_name: String = String(tag["name"])
	var state: String = String(tag["state"])
	var remote: String = _session.default_remote()
	var lines: PackedStringArray = [tag_name]
	if state == "remote":
		lines.append(tr("Only on %s") % remote)
	else:
		var details: Dictionary = _session.tag_details(tag_name)
		var tagger: String = String(tag["tagger"])
		var email: String = String(details.get("tagger_email", ""))
		if bool(tag["annotated"]):
			lines.append(tr("Annotated by %s") % (tagger + (" <%s>" % email if not email.is_empty() else ""))
					if not tagger.is_empty() else tr("Annotated"))
		else:
			lines.append(tr("Lightweight"))
		if not String(tag["subject"]).is_empty():
			lines.append(String(tag["subject"]))
		var body: PackedStringArray = String(details.get("body", "")).split("\n", false)
		for i: int in mini(body.size(), BODY_LINES):
			lines.append(body[i])
		if body.size() > BODY_LINES:
			lines.append("…")
	var commit: String = ShortHash.of(String(tag["commit"]))
	var time: int = int(tag["time"])
	lines.append(commit + (" · " + RelativeDate.exact(time, RelativeDate.local_offset()) if time > 0 else ""))
	match state:
		"pushed":
			lines.append(tr("On %s") % remote)
		"local":
			lines.append(tr("Not on %s") % remote)
		"differs":
			lines.append(tr("%s has it at another commit") % remote)
	return "\n".join(lines)


## The menus' target for row `row`: a local tag, or a tag only the remote
## has (`remote_tag`).
func _ref_of(row: int) -> Dictionary:
	var tag: Dictionary = _rows_by_name.get(list().row(row).get("key", ""), {})
	if tag.is_empty():
		return {}
	var tag_name: String = String(tag["name"])
	if String(tag["state"]) == "remote":
		return {"type": "remote_tag", "name": "refs/tags/" + tag_name, "short": tag_name,
			"commit": String(tag["commit"])}
	return {"type": "tag", "name": "refs/tags/" + tag_name, "short": tag_name, "commit": String(tag["commit"]),
		"is_head": false, "upstream": ""}


## Runs action `id` on row `row` when it can run.
func _run_on(row: int, id: StringName) -> void:
	var ref: Dictionary = _ref_of(row)
	if ref.is_empty() or _page == null:
		return
	_page.ref_scope(ref).call(func() -> bool:
		if Actions.is_enabled(id):
			Actions.run_action(id)
		return true)


func _activate(row: int) -> void:
	_run_on(row, &"tag.show_in_history")


func _delete(row: int) -> void:
	var ref: Dictionary = _ref_of(row)
	_run_on(row, &"tag.delete_remote" if String(ref.get("type", "")) == "remote_tag" else &"tag.delete")


func _menu(row: int, at: Vector2) -> void:
	var ref: Dictionary = _ref_of(row)
	if ref.is_empty() or _page == null:
		return
	_row_menu.scope = _page.ref_scope(ref)
	var entries: Array = Menus.tag_window(String(ref["type"]) == "remote_tag")
	var shown: int = int(_row_menu.scope.call(func() -> int: return _row_menu.fill(entries)))
	if shown > 0:
		_row_menu.open_at(at)


func _tool_pressed(id: String) -> void:
	match id:
		"new":
			_new_tag()
		"push_all":
			_ops.push_all_tags()


func _new_tag() -> void:
	var head: String = _session.current_branch()
	_ops.new_tag("HEAD", head if not head.is_empty() else "HEAD")
