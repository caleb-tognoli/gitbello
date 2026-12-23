class_name RemotesDialog
extends ManageWindow
## Repository → Remotes… (UX.md): the remotes, each with its host's icon,
## its fetch URL (and after ↑ where pushes go, when that differs) and a
## "default" chip on the remote pushes and tag states use, and how long ago
## it was last fetched. A filter (name, URLs); right-click or a row's ⋯ opens its menu (`Menus.remote_window`, run
## through the registry with the row as the menu's target,
## `RepoTab.ref_scope`); Enter or a double-click changes its URL; Delete
## asks to remove it. After the filter: Add (Add remote…, which fetches it).
##
## The rows rebuild when the refs change (adding, renaming, removing a remote
## or changing a URL refreshes them) and after fetches, keeping the filter
## and the selection; a renamed remote stays selected under its new name.
## The forms are RepoOps'.

## Jobs after which the rows rebuild without waiting for the refs.
const RELOAD_LABELS: PackedStringArray = ["fetch", "auto-fetch", "add remote", "rename remote",
	"remove remote", "set remote URL", "set push URL"]

var _ops: RepoOps = null
var _session: RepoSession = null
## The repository tab whose remotes show: the menus' target is set on it.
var _page: RepoTab = null
var _row_menu: ActionMenu = ActionMenu.new()
## `RepoSession.remote_list` as last read.
var _remotes: Array[Dictionary] = []
## A remote just renamed: selected once the rows list it.
var _follow: String = ""


func _ready() -> void:
	super()
	title = tr("Remotes")
	add_tool("add", "Add (remote)", AppTheme.icon(&"Add"), "Add remote…")
	add_child(_row_menu)


## Shows the remotes of `ops`' worktree, open in `page`. The filter stays as
## it was for the next open.
func open(ops: RepoOps, page: RepoTab) -> void:
	if _session != null and _session.refs_changed.is_connected(_reload):
		_session.refs_changed.disconnect(_reload)
		_session.job_finished.disconnect(_on_job_finished)
		_session.fetch_times_changed.disconnect(_rebuild)
		_ops.remote_renamed.disconnect(_on_renamed)
	_ops = ops
	_page = page
	_session = ops.session
	_session.refs_changed.connect(_reload)
	_session.job_finished.connect(_on_job_finished)
	_session.fetch_times_changed.connect(_rebuild)
	_ops.remote_renamed.connect(_on_renamed)
	_reload()
	popup_window()


## The session shown (for tests).
func session() -> RepoSession:
	return _session


## The row menu (for tests and the visual script).
func menu() -> ActionMenu:
	return _row_menu


## Shows `remote_name`'s menu at screen position `at` (for tests and the
## visual script); false when no row has that name.
func show_menu_of(remote_name: String, at: Vector2) -> bool:
	var index: int = list().index_of(remote_name)
	if index < 0:
		return false
	list().select_only(index)
	_menu(index, at)
	return true


## The host icon of a remote on `host` (`RepoSession.remote_list`'s), or
## GitRemote for one on no known host.
static func host_icon(host: String) -> StringName:
	return &"GitRemote" if host.is_empty() else StringName("Host" + host.replace(" ", ""))


func _reload() -> void:
	if _session == null:
		return
	_remotes = _session.remote_list()
	_rebuild()


func _on_job_finished(_job: int, label: String, _ok: bool, _error: Dictionary) -> void:
	if visible and label in RELOAD_LABELS:
		_reload()


func _on_renamed(old: String, new: String) -> void:
	if visible and list().selected_key() == old:
		_follow = new
		_reload()


func _rebuild() -> void:
	if _session == null:
		return
	show_rows(_rows(), not _remotes.is_empty())
	if not _follow.is_empty() and list().index_of(_follow) >= 0:
		list().select_key(_follow)
		_follow = ""


func _rows() -> Array[Dictionary]:
	var default: String = _session.default_remote()
	var query: String = filter_field().text().strip_edges().to_lower()
	var out: Array[Dictionary] = []
	for remote: Dictionary in _remotes:
		if not query.is_empty() and not _matches(remote, query):
			continue
		out.append(_row_of(remote, default))
	return out


## Whether `remote` matches the filter `query` (lower case): its name or one
## of its URLs.
static func _matches(remote: Dictionary, query: String) -> bool:
	var fields: PackedStringArray = [String(remote["name"]), String(remote["fetch_url"])]
	fields.append_array(PackedStringArray(remote.get("push_urls", PackedStringArray())))
	for field: String in fields:
		if field.to_lower().contains(query):
			return true
	return false


func _row_of(remote: Dictionary, default: String) -> Dictionary:
	var remote_name: String = String(remote["name"])
	var text: String = String(remote["fetch_url"])
	if RepoOps.has_push_url(remote):
		text += "  ↑ " + String(remote["push_url"])
	var chip: Dictionary = {"text": tr("default"), "tone": &"accent"} if remote_name == default else {}
	var seconds: int = _session.seconds_since_fetch(remote_name)
	return {"key": remote_name, "icon": host_icon(String(remote.get("host", ""))), "name": remote_name,
		"text": text, "age": RelativeDate.short(-seconds, 0) if seconds >= 0 else "", "muted": false, "chip": chip}


func _show_empty(state: EmptyState) -> void:
	# Text only: Add is on the toolbar.
	state.show_compact(&"GitRemote", "No remotes")


func _tooltip(row: int) -> String:
	var remote: Dictionary = _ops.remote_info(String(list().row(row).get("key", ""))) if _ops != null else {}
	if remote.is_empty():
		return ""
	var host: String = String(remote.get("host", ""))
	var lines: PackedStringArray = [String(remote["name"]) + (" · " + host if not host.is_empty() else "")]
	lines.append(tr("Fetch: %s") % String(remote["fetch_url"]))
	if RepoOps.has_push_url(remote):
		for url: String in PackedStringArray(remote["push_urls"]):
			lines.append(tr("Push: %s") % url)
	else:
		lines.append(tr("Pushes to the same URL"))
	if String(remote["name"]) == _session.default_remote():
		lines.append(tr("Default: pushes and tag states use it"))
	var seconds: int = _session.seconds_since_fetch(String(remote["name"]))
	if seconds >= 0:
		lines.append(tr("Fetched %s") % RepoOps.ago(seconds))
	return "\n".join(lines)


## The menus' target for row `row`.
func _ref_of(row: int) -> Dictionary:
	var remote_name: String = String(list().row(row).get("key", ""))
	if remote_name.is_empty():
		return {}
	return {"type": "remote_repo", "name": remote_name, "short": remote_name}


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
	_run_on(row, &"remote.change_url")


func _delete(row: int) -> void:
	_run_on(row, &"remote.remove")


func _menu(row: int, at: Vector2) -> void:
	var ref: Dictionary = _ref_of(row)
	if ref.is_empty() or _page == null:
		return
	_row_menu.scope = _page.ref_scope(ref)
	var shown: int = int(_row_menu.scope.call(func() -> int: return _row_menu.fill(Menus.remote_window())))
	if shown > 0:
		_row_menu.open_at(at)


func _tool_pressed(id: String) -> void:
	if id == "add" and Actions.is_enabled(&"remote.add"):
		Actions.run_action(&"remote.add")
