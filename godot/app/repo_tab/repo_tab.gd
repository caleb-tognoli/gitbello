class_name RepoTab
extends Control
## One repository tab (UX.md): the strip of worktree chips (only once the
## repository has linked worktrees) and the view of the selected worktree. A worktree's view (and session) is made the first
## time its chip is chosen. What the shell asks of "the current tab" (its
## session, operations, views and menus) is the selected worktree's.

## Title, worktrees or state may have changed.
signal state_changed()
## Something the user should read.
signal notice(title: String, message: String)
## Something in this tab was asked for from elsewhere (a toast): show it.
signal front_requested()

const WORKTREE_VIEW: PackedScene = preload("res://app/repo_tab/worktree_view.tscn")
## The selected worktree's session.
var session: RepoSession:
	get:
		return _active.session if _active != null else null
## The selected worktree's view (History or Changes).
var view: WorktreeView.View:
	get:
		return _active.view if _active != null else WorktreeView.View.HISTORY
## Shows job progress and results; set before `setup`.
var feedback: Feedback = null
## Runs what Back returns from, in every worktree.
var steps: Steps = Steps.new()

var _views: Array[WorktreeView] = []
var _active: WorktreeView = null
## A worktree delete waiting for the shown worktree to load: `{path, force,
## branch}`, or empty.
var _pending_delete: Dictionary = {}
## A worktree move waiting for the shown worktree to load (see
## `_move_worktree`), or empty.
var _pending_move: Dictionary = {}
## A land waiting for the shown worktree to load (see `_land_worktree`).
var _pending_land: Dictionary = {}
## The missing worktree whose chip was chosen (a `worktrees()` entry): the
## missing panel shows instead of a view, with Locate… and Delete…; else {}.
var _missing: Dictionary = {}
## The missing worktree whose panel closed because the list changed: Locate…'s
## result can come after the list that has it, and still shows it.
var _missing_left: String = ""
## The views of worktrees whose folder went away with unsaved edits in them:
## kept, with the missing panel in their place, until Locate… finds the
## folder or the edits are dropped.
var _gone: Array[WorktreeView] = []
## The worktree shown before the one shown now (Previous worktree), or "";
## kept for this run only.
var _previous: String = ""
## The places Back and Forward go to, across the worktrees; for this run only.
var _jumps: Jumps = Jumps.new()
## Counts Back and Forward, so that a newer one ends the wait of the one before.
var _going: int = 0
var _missing_panel: CenterContainer = CenterContainer.new()
var _missing_label: Label = Label.new()
var _locate_button: Button = Button.new()
var _missing_delete_button: Button = Button.new()
## Under the worktree row while an SSH tab's host can't be reached.
var _disconnected: DisconnectedBar = DisconnectedBar.new()

@onready var _strip: WorktreeStrip = %Strip
@onready var _pages: Control = %Pages


func _ready() -> void:
	steps.place = _here
	steps.spot = _spot
	steps.taken.connect(func(from: Dictionary) -> void:
		_jumps.record(from["worktree"], from["view"], from["key"], from["state"]))
	_strip.worktree_chosen.connect(func(path: String) -> void: show_worktree(path))
	_strip.worktree_menu_requested.connect(_on_chip_menu)
	_strip.list_menu_requested.connect(func(wt: Dictionary, at: Vector2) -> void:
		_on_chip_menu(wt, at, _strip.all_list()))
	_strip.list_delete_requested.connect(_on_list_delete)
	_strip.new_worktree_requested.connect(func(branch: String) -> void:
		if _active != null:
			_active.ops().new_worktree(branch))
	_strip.worktree_reveal_requested.connect(func(wt: Dictionary) -> void:
		if _active != null and not bool(wt["prunable"]):
			_active.ops().show_in_file_manager(String(wt["path"])))
	_build_missing_panel()
	_disconnected.name = "Disconnected"
	_disconnected.session_source = func() -> RepoSession: return session
	_disconnected.reconnected.connect(func() -> void:
		for v: WorktreeView in _views:
			if v.session != null:
				v.session.refresh())
	_disconnected.changed.connect(func() -> void: state_changed.emit())
	_strip.get_parent().add_child(_disconnected)
	_strip.get_parent().move_child(_disconnected, _strip.get_index() + 1)


## The panel a missing worktree's chip shows: its folder, that it no longer
## exists, and Locate… / Delete….
func _build_missing_panel() -> void:
	_missing_panel.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_missing_panel.hide()
	var box: VBoxContainer = VBoxContainer.new()
	_missing_panel.add_child(box)
	_missing_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	box.add_child(_missing_label)
	var buttons: HBoxContainer = HBoxContainer.new()
	buttons.alignment = BoxContainer.ALIGNMENT_CENTER
	box.add_child(buttons)
	_locate_button.theme_type_variation = &"PrimaryButton"
	_locate_button.pressed.connect(func() -> void:
		if _active != null and not _missing.is_empty():
			_active.ops().locate_worktree(worktree_ref(_missing)))
	buttons.add_child(_locate_button)
	_missing_delete_button.pressed.connect(func() -> void:
		if _active != null and not _missing.is_empty():
			_active.ops().remove_worktree(worktree_ref(_missing)))
	buttons.add_child(_missing_delete_button)
	_pages.add_child(_missing_panel)
	_update_missing_texts()


func _update_missing_texts() -> void:
	_locate_button.text = tr("Locate…")
	_locate_button.icon = Actions.icon(&"worktree.locate")
	_missing_delete_button.text = tr("Delete…")
	_missing_delete_button.icon = Actions.icon(&"worktree.remove")
	_locate_button.visible = not bool(_missing.get("unlisted", false))
	if not _missing.is_empty():
		_missing_label.text = tr("%s\n\nThis worktree's folder no longer exists.") % String(_missing["path"])


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_update_missing_texts()


## Shows the worktree of `first` (taking ownership of the session).
func setup(first: RepoSession) -> void:
	_activate(_add_view(first))


## Shows worktree `path`, making its view first if needed (a missing linked
## worktree shows the missing panel). Returns whether it is shown (false when
## its folder cannot be opened).
func show_worktree(path: String) -> bool:
	var existing: WorktreeView = view_for(path)
	if existing != null and not _gone.has(existing):
		_activate(existing)
		return true
	var listed: Dictionary = _listed(path)
	if bool(listed.get("prunable", false)) and not bool(listed.get("is_main", false)) and _active != null:
		_show_missing(listed)
		return true
	var opened: RepoSession = Core.open_session(path)
	if opened == null:
		notice.emit("Cannot open the worktree", L10n.runtime_error(Core.start_error()))
		return false
	_activate(_add_view(opened))
	return true


## The view of worktree `path` (as git or the user wrote it), or null.
func view_for(path: String) -> WorktreeView:
	for v: WorktreeView in _views:
		if Paths.same(v.worktree_path(), path) or Paths.same(v.repo_path(), path):
			return v
	return null


## The missing worktree shown in place of a view (`worktrees()` entry), or {}.
func missing_worktree() -> Dictionary:
	return _missing


## The missing panel's Locate… and Delete… buttons, for tests.
func missing_buttons() -> Array[Button]:
	return [_locate_button, _missing_delete_button]


## The panel's text, for tests ("" while hidden).
func missing_text() -> String:
	return _missing_label.text if _missing_panel.visible else ""


## `worktrees()`'s entry for `path`, or {}.
func _listed(path: String) -> Dictionary:
	for wt: Dictionary in worktrees():
		if Paths.same(String(wt["path"]), path):
			return wt
	return {}


## Shows missing worktree `wt` in place of the selected worktree's view,
## which stays the tab's session (its operations run the panel's buttons).
func _show_missing(wt: Dictionary) -> void:
	if _active.reword_dirty():
		_active.leave_reword(_show_missing.bind(wt), _refresh_strip)
		return
	_remember_previous(String(wt["path"]))
	steps.run(func() -> void:
		_missing = wt)
	_missing_left = ""
	for v: WorktreeView in _views:
		v.visible = false
	_missing_panel.show()
	_update_missing_texts()
	_refresh_strip()
	state_changed.emit()


## Hides the missing panel and shows the selected worktree's view again.
func _hide_missing() -> void:
	if _missing.is_empty():
		return
	_missing = {}
	_missing_panel.hide()
	if _active != null:
		_active.visible = true


## Whether `path` is one of this repository's worktrees.
func has_worktree(path: String) -> bool:
	if view_for(path) != null:
		return true
	for wt: Dictionary in worktrees():
		if Paths.same(String(wt["path"]), path):
			return true
	return false


## Closes the view (and session) of worktree `path`, if open; a closed
## selected worktree hands over to the main one, or `to_previous` to the one
## shown before it while that is still there. Its views stay saved (a moved
## worktree takes them along); `forget_worktree` drops them.
func close_worktree(path: String, to_previous: bool = false) -> void:
	var v: WorktreeView = view_for(path)
	if v == null:
		return
	v.save_views()
	var was_active: bool = v == _active
	# Read before the view goes: it may be the only one that knows.
	var main: String = main_worktree()
	var previous: String = previous_worktree() if to_previous else ""
	if not previous.is_empty() and (Paths.same(previous, path) or bool(_listed(previous).get("prunable", false))):
		previous = ""
	_views.erase(v)
	_gone.erase(v)
	Core.close_session(v.session)
	v.queue_free()
	if was_active:
		_active = null
		if not previous.is_empty() and show_worktree(previous):
			return
		if not main.is_empty() and not Paths.same(main, path) and show_worktree(main):
			return
		if not _views.is_empty():
			_activate(_views[0])
	_refresh_strip()
	state_changed.emit()


## The sessions of its open worktrees, the selected one's first.
func sessions() -> Array[RepoSession]:
	var out: Array[RepoSession] = []
	for v: WorktreeView in [_active] + _views:
		if v != null and not out.has(v.session):
			out.append(v.session)
	return out


## The first worktree with an inline reword not saved yet in History, or null.
func reword_view() -> WorktreeView:
	for v: WorktreeView in [_active] + _views:
		if v != null and v.reword_dirty():
			return v
	return null


## Closes every worktree (the tab closes); their saved views are forgotten.
func close_all() -> void:
	for v: WorktreeView in _views:
		v.changes().group_chips().save_now()
		v.forget_views()
		Core.close_session(v.session)
	_views.clear()
	_gone.clear()
	_active = null


## Closes worktree `path` (its chip's Close, or it was deleted) and forgets
## the views saved for it.
func forget_worktree(path: String) -> void:
	var v: WorktreeView = view_for(path)
	close_worktree(path, true)
	if v != null:
		v.forget_views()


## Saves every worktree's views (the app quits).
func save_views() -> void:
	for v: WorktreeView in _views:
		v.save_views()


## Moves the views out (to another tab of the same repository).
func release_views() -> Array[WorktreeView]:
	var out: Array[WorktreeView] = _views.duplicate()
	for v: WorktreeView in out:
		_pages.remove_child(v)
		_disconnect(v)
	_views.clear()
	_active = null
	return out


## Takes over `v` from another tab.
func adopt(v: WorktreeView) -> void:
	_pages.add_child(v)
	v.steps = steps
	_connect(v)
	_views.append(v)
	v.hide()
	_refresh_strip()


func views() -> Array[WorktreeView]:
	return _views


func active_view() -> WorktreeView:
	return _active


## The repository's worktrees (`RepoSession.worktrees()` of the selected one,
## or of another open one while the selected one has not read them yet), with
## `unsaved`, how many files have unsaved edits. A worktree gone with some
## reads as `prunable`, also once git lists it no more (`unlisted`).
func worktrees() -> Array[Dictionary]:
	var list: Array[Dictionary] = []
	for v: WorktreeView in [_active] + _views:
		if v != null and list.is_empty():
			list = v.session.worktrees()
	if list.is_empty():
		return list
	for v: WorktreeView in _views:
		var unsaved: int = v.session.unsaved_files().size()
		var gone: bool = _gone.has(v)
		if unsaved == 0 and not gone:
			continue
		var row: Dictionary = {}
		for wt: Dictionary in list:
			if Paths.same(String(wt["path"]), v.worktree_path()):
				row = wt
		if row.is_empty() and gone:
			row = _unread_worktree(v)
			row["is_main"] = false
			row["is_current"] = false
			row["unlisted"] = true
			list.append(row)
		row["unsaved"] = unsaved
		if gone:
			row["prunable"] = true
	return list


## A row of `worktrees()` for `v`'s worktree before git listed it.
func _unread_worktree(v: WorktreeView) -> Dictionary:
	return {"path": v.worktree_path(), "name": v.worktree_path().replace("\\", "/").get_file(),
		"branch": v.session.current_branch(), "head": "", "detached": false, "bare": false, "locked": false,
		"lock_reason": "", "prunable": false, "is_main": true, "is_current": true, "changed": -1,
		"unsaved": v.session.unsaved_files().size()}


## The main worktree's path, or "" until known.
func main_worktree() -> String:
	for v: WorktreeView in [_active] + _views:
		if v != null and not v.session.main_worktree().is_empty():
			return v.session.main_worktree()
	return ""


## What identifies the repository: its main worktree, else the selected path.
## On Windows with forward slashes, as git prints the main worktree, so the
## key reads the same before the worktrees are read (the selected path is
## `C:\...`) and after (the palette's recent picks are saved under it).
func key() -> String:
	var main: String = main_worktree()
	var path: String = main if not main.is_empty() else repo_path()
	return path.replace("\\", "/") if OS.has_feature("windows") else path


## Whether the repository is on an SSH host (docs/SSH.md).
func is_ssh() -> bool:
	return session != null and session.is_ssh()


## The host's name for the tab's host chip, "" for a local repository.
func host_name() -> String:
	return String(Core.ssh_location(repo_path()).get("name", ""))


## The SSH host while it can't be reached, else "".
func disconnected_host() -> String:
	return _disconnected.host_down()


## The disconnected strip (tests and visual scripts).
func disconnected_bar() -> DisconnectedBar:
	return _disconnected


## The selected worktree's session key (as opened).
func repo_path() -> String:
	return _active.repo_path() if _active != null else ""


## The tab title: the repository's name.
func title() -> String:
	var main: String = main_worktree()
	if not main.is_empty():
		return main.replace("\\", "/").trim_suffix("/").get_file()
	return session.display_name() if session != null else ""


## The tab's status marker (`StatusMarker`): a conflict or an operation in
## any worktree, else unsaved edits, else changed files in any.
func marker() -> StringName:
	return StatusMarker.of_worktrees(worktrees())


## One line per worktree, `name · branch`: the tab's plain tooltip (its card
## is a `RepoTabCard`).
func summary() -> String:
	var lines: PackedStringArray = PackedStringArray()
	for wt: Dictionary in WorktreeStrip._ordered(worktrees(), key()):
		lines.append("%s · %s" % [String(wt["name"]), String(wt["branch"])])
	return "\n".join(lines) if not lines.is_empty() else repo_path()


## The worktree shown: the missing one whose panel shows, else the selected
## worktree's path ("" before one is selected).
func shown_path() -> String:
	if not _missing.is_empty():
		return String(_missing["path"])
	return _active.worktree_path() if _active != null else ""


## The worktree shown before this one, while it is still one of the
## repository's worktrees; else "".
func previous_worktree() -> String:
	if _previous.is_empty() or Paths.same(_previous, shown_path()) or _listed(_previous).is_empty():
		return ""
	return _previous


## Shows the worktree shown before this one (Previous worktree).
func show_previous_worktree() -> bool:
	var path: String = previous_worktree()
	return not path.is_empty() and show_worktree(path)


func _remember_previous(next: String) -> void:
	var was: String = shown_path()
	if not was.is_empty() and not Paths.same(was, next):
		_previous = was


## Shows chip `index` (0-based) of the strip.
func select_chip(index: int) -> bool:
	var path: String = _strip.path_at(index)
	return not path.is_empty() and show_worktree(path)


func strip() -> WorktreeStrip:
	return _strip


func has_error() -> bool:
	return _active != null and _active.has_error()


## Whether the repository has not opened because its SSH host can't be
## reached: the core opens it once the host answers (docs/SSH.md).
func awaits_host() -> bool:
	return is_ssh() and String(session.open_error().get("kind", "")) == "ssh_connect"


# --- The selected worktree's parts (what the shell's actions act on) -----------

func ops() -> RepoOps:
	return _active.ops()


func history() -> HistoryView:
	return _active.history()


func changes() -> ChangesView:
	return _active.changes()


func show_view(which: WorktreeView.View) -> void:
	_active.show_view(which)


func focus_view() -> void:
	if _active != null:
		_active.focus_view()


## Shows the view last chosen in any worktree (the tab was just selected).
func show_shared_view() -> void:
	if _active != null:
		_active.show_shared_view()


func ref_target() -> Dictionary:
	return _active.ref_target() if _active != null else {}


func commit_target() -> Dictionary:
	return _active.commit_target() if _active != null else {}


## See `WorktreeView.ref_scope`.
func ref_scope(ref: Dictionary) -> Callable:
	return _active.ref_scope(ref)


func show_menu(ids: Array, at_position: Vector2) -> void:
	_active.show_menu(ids, at_position)


func close_menu() -> void:
	_active.close_menu()


func context_menu() -> PopupMenu:
	return _active.context_menu()


func menu_labels() -> PackedStringArray:
	return _active.menu_labels()


func press_menu(label: String) -> bool:
	return _active.press_menu(label)


func menu_ids() -> Array[StringName]:
	return _active.menu_ids()


func press_menu_id(id: StringName) -> bool:
	return _active.press_menu_id(id)


# --- Back and forward -----------------------------------------------------------

## How long a worktree Back opens may take to be read (ms).
const OPEN_MSEC: int = 10000


## Whether Back (or `forward`) has somewhere to go.
func can_go(forward: bool) -> bool:
	return not _next_place(forward).is_empty()


## Shows the place the last step left, or `forward` the one Back left; asks
## about an inline reword first, and Cancel stays.
func go(forward: bool) -> void:
	if not can_go(forward):
		return
	if _missing.is_empty() and _active != null and _active.reword_dirty():
		_active.leave_reword(go.bind(forward))
		return
	var here: Dictionary = _here()
	var spot: Dictionary = _spot_or_none()
	var state: Dictionary = here.get("state", {})
	var place: Dictionary = _jumps.go(forward, spot["worktree"], spot["view"], spot["key"], state)
	_going += 1
	var turn: int = _going
	var path: String = String(place["worktree"])
	if _active == null or not _missing.is_empty() or view_for(path) != _active:
		var shown: Array[bool] = [false]
		steps.quietly(func() -> void: shown[0] = show_worktree(path))
		if not shown[0]:
			return
	var v: WorktreeView = view_for(path)
	var until: int = Time.get_ticks_msec() + OPEN_MSEC
	while v != null and not v.session.is_ready():
		await get_tree().process_frame
		if turn != _going or not is_instance_valid(v) or v != _active or Time.get_ticks_msec() > until:
			return
	if v != null:
		v.places.go_to(place)


## The place `go` shows; those that are gone are dropped on the way.
func _next_place(forward: bool) -> Dictionary:
	var spot: Dictionary = _spot_or_none()
	while true:
		var place: Dictionary = _jumps.next(forward, spot["worktree"], spot["view"], spot["key"])
		if place.is_empty() or not _is_gone(place):
			return place
		_jumps.drop_next(forward, spot["worktree"], spot["view"], spot["key"])
	return {}


## Whether `place` can't be shown any more, its worktree deleted say.
func _is_gone(place: Dictionary) -> bool:
	var path: String = String(place["worktree"])
	if path.is_empty():
		return true
	var v: WorktreeView = view_for(path)
	if v != null and not _gone.has(v):
		return v.places.is_gone(place)
	var listed: Dictionary = _listed(path)
	return not worktrees().is_empty() and (listed.is_empty() \
			or (bool(listed.get("prunable", false)) and not bool(listed.get("is_main", false))))


## The place on screen (`ViewPlaces.here`); empty on the missing panel.
func _here() -> Dictionary:
	return _active.places.here() if _active != null and _missing.is_empty() else {}


func _spot() -> Dictionary:
	return _active.places.spot() if _active != null and _missing.is_empty() else {}


func _spot_or_none() -> Dictionary:
	var spot: Dictionary = _spot()
	return spot if not spot.is_empty() else {"worktree": "", "view": "", "key": ""}


# --- Internals ------------------------------------------------------------------

func _add_view(opened: RepoSession) -> WorktreeView:
	var v: WorktreeView = WORKTREE_VIEW.instantiate() as WorktreeView
	v.feedback = feedback
	_pages.add_child(v)
	v.steps = steps
	v.setup(opened)
	_connect(v)
	_views.append(v)
	if feedback != null:
		feedback.watch(opened)
	return v


func _connect(v: WorktreeView) -> void:
	v.state_changed.connect(_on_view_state.bind(v))
	v.notice.connect(_forward_notice)
	v.worktree_open_requested.connect(_on_open_requested)
	v.worktree_conflicts_requested.connect(_on_conflicts_requested)
	v.worktree_run_requested.connect(_on_run_requested)
	v.worktree_close_requested.connect(forget_worktree)
	v.worktree_delete_requested.connect(_delete_worktree)
	v.worktree_shelf_requested.connect(_show_shelf)
	v.worktree_move_requested.connect(_move_worktree)
	v.worktree_land_requested.connect(_land_worktree)
	v.worktree_located.connect(_on_worktree_located)
	v.worktree_missing.connect(_on_worktree_missing.bind(v))
	v.session.unsaved_files_changed.connect(_on_unsaved_changed)


func _disconnect(v: WorktreeView) -> void:
	for sig: Signal in [v.state_changed, v.notice, v.worktree_open_requested, v.worktree_conflicts_requested,
			v.worktree_run_requested, v.worktree_close_requested, v.worktree_delete_requested,
			v.worktree_shelf_requested, v.worktree_move_requested, v.worktree_land_requested, v.worktree_located,
			v.worktree_missing, v.session.unsaved_files_changed]:
		for connection: Dictionary in sig.get_connections():
			var callable: Callable = connection["callable"]
			if callable.get_object() == self:
				sig.disconnect(callable)


func _forward_notice(title_text: String, message: String) -> void:
	notice.emit(title_text, message)


func _on_open_requested(path: String) -> void:
	show_worktree(path)


## A Restack stopped on conflicts in worktree `path`: show it on its resolver.
func _on_conflicts_requested(path: String) -> void:
	steps.run(func() -> void:
		if show_worktree(path) and view_for(path) != null:
			view_for(path).show_conflicts())


## Shows worktree `path`, then runs `run` with its operations once `branch`
## shows there; nothing when the worktree did not show (an inline reword
## kept the other one, or its folder is gone).
func _on_run_requested(path: String, branch: String, run: Callable) -> void:
	if show_worktree(path) and view_for(path) != null and view_for(path) == _active:
		var there: RepoOps = _active.ops()
		there.when_on_branch(branch, run.bind(there))


func _activate(v: WorktreeView) -> void:
	if _active != null and _active != v and _active.reword_dirty() and _views.has(_active):
		_active.leave_reword(_activate.bind(v), _refresh_strip)
		return
	_remember_previous(v.worktree_path())
	steps.run(func() -> void:
		_missing = {}
		_missing_left = ""
		_missing_panel.hide()
		_active = v
		for other: WorktreeView in _views:
			other.visible = other == v
		_refresh_strip()
		v.show_shared_view())
	_disconnected.watch(is_ssh())
	state_changed.emit()


## A linked worktree deleted outside gitbello (a task cleaning up after
## itself) closes without a word, showing the previous worktree if it was shown;
## only a missing main worktree says so. One with unsaved edits stays, as a
## missing worktree. Deferred: the session closes once the core has delivered
## its events.
func _on_worktree_missing(path: String, v: WorktreeView) -> void:
	var main: String = main_worktree()
	if main.is_empty() or Paths.same(main, path):
		v.show_missing()
		return
	if v.unsaved().has_any():
		_keep_gone.call_deferred(path, v)
	else:
		_drop_worktree.call_deferred(path)


## Keeps the view of a worktree whose folder went away with unsaved edits in
## it: the missing panel takes its place when it was shown.
func _keep_gone(path: String, v: WorktreeView) -> void:
	if not is_instance_valid(v) or not _views.has(v) or _gone.has(v):
		return
	var main: String = main_worktree()
	_gone.append(v)
	if v == _active and show_worktree(main):
		_show_missing(_listed(path))
	_refresh_strip()
	state_changed.emit()


## Unsaved files came or went: the markers, and the worktrees kept for them
## alone.
func _on_unsaved_changed() -> void:
	for v: WorktreeView in _gone.duplicate():
		if not v.unsaved().has_any():
			_drop_gone.call_deferred(v)
	_refresh_strip()
	state_changed.emit()


## Forgets a worktree kept for its unsaved edits once it has none.
func _drop_gone(v: WorktreeView) -> void:
	if is_instance_valid(v) and _gone.has(v) and not v.unsaved().has_any():
		_drop_worktree(v.worktree_path())


## Closes deleted worktree `path` and forgets what was saved for it (views,
## commit groups).
func _drop_worktree(path: String) -> void:
	forget_worktree(path)
	Core.forget_commit_groups(path)


func _on_view_state(v: WorktreeView) -> void:
	if v == _active:
		_refresh_strip()
		_run_pending_delete()
		_run_pending_move()
		_run_pending_land()
	state_changed.emit()


## Shows shelf `oid` in the worktree on screen: shelves are the repository's.
func _show_shelf(oid: String) -> void:
	front_requested.emit()
	if _active != null:
		_active.show_shelf(oid)


## Deletes worktree `path` (with `branch` and remote branch `remote` unless
## empty; `shelve` its changes first) from another worktree: its own view
## closes first, showing the previous worktree if it was the one shown.
func _delete_worktree(path: String, force: bool, branch: String, remote: String, loose: Dictionary,
		shelve: bool) -> void:
	_drop_worktree(path)
	_pending_delete = {"path": path, "force": force, "branch": branch, "remote": remote, "loose": loose,
		"shelve": shelve}
	_run_pending_delete()


## Runs the pending delete once the shown worktree has loaded.
func _run_pending_delete() -> void:
	if _pending_delete.is_empty() or _active == null or not _active.session.is_ready():
		return
	var pending: Dictionary = _pending_delete
	_pending_delete = {}
	_active.ops().delete_worktree(String(pending["path"]), bool(pending["force"]), String(pending["branch"]),
			String(pending["remote"]), pending["loose"] as Dictionary, bool(pending["shelve"]))


## Moves worktree `from` to folder `to` from another worktree (`undo`: takes
## back the repository's newest move, `to` its old folder): its own view
## closes first (`RepoOps` asked about its unsaved edits), showing the main worktree,
## and opens again at the new folder when it was the one shown, or at the old
## one when the move failed.
func _move_worktree(from: String, to: String, undo: bool) -> void:
	var v: WorktreeView = view_for(from)
	if v != null and v.reword_dirty():
		v.leave_reword(_move_worktree.bind(from, to, undo))
		return
	var shown: bool = v != null and v == _active and _missing.is_empty()
	close_worktree(from)
	_pending_move = {"from": from, "to": to, "undo": undo, "shown": shown}
	_run_pending_move()


## Runs the pending move once the shown worktree has loaded.
func _run_pending_move() -> void:
	if _pending_move.is_empty() or _active == null or not _active.session.is_ready():
		return
	var pending: Dictionary = _pending_move
	_pending_move = {}
	_active.ops().run_worktree_move(pending, _after_move.bind(pending))


## Lands a worktree as `spec` says (`RepoOps.run_land`). One whose folder goes
## closes first, showing the worktree it lands in if it was the one shown.
func _land_worktree(spec: Dictionary) -> void:
	var path: String = String(spec["path"])
	var v: WorktreeView = view_for(path)
	if v != null and v.reword_dirty():
		v.leave_reword(_land_worktree.bind(spec))
		return
	var shown: bool = v != null and v == _active and _missing.is_empty()
	if PackedStringArray(spec["parts"]).has("folder"):
		if shown and not String(spec["site"]).is_empty():
			show_worktree(String(spec["site"]))
		forget_worktree(path)
	_pending_land = spec.merged({"shown": shown})
	_run_pending_land()


## Runs the pending land once the shown worktree has read the worktrees and
## branches.
func _run_pending_land() -> void:
	if _pending_land.is_empty() or _active == null or _active.session.worktrees().is_empty() \
			or _active.session.branch_refs().is_empty():
		return
	var pending: Dictionary = _pending_land
	_pending_land = {}
	_active.ops().run_land(pending, _after_land.bind(pending))


## A land ended: `done` is `RepoSession.landed`, or {} when it failed. One
## that stopped shows where, to resolve or to commit the squash; else the
## worktree it landed in shows when the landed one did.
func _after_land(done: Dictionary, spec: Dictionary) -> void:
	if done.is_empty():
		return
	for path: String in PackedStringArray(done["folders"]):
		Core.forget_commit_groups(path)
	var site: String = String(done["site"])
	match String(done["stopped"]):
		"conflict":
			_on_conflicts_requested(site)
		"squash":
			_on_run_requested(site, String(done["target"]), func(there: RepoOps) -> void:
				there.suggest_squash(spec["commits"], String(done["branch"]), String(done["target"])))
		_:
			if bool(spec["shown"]) and view_for(String(spec["path"])) == _active:
				show_worktree(site)


## A move ended: `moved` is `{from, to}`, or {} when it failed. The UI state
## kept for the worktree goes with it.
func _after_move(moved: Dictionary, pending: Dictionary) -> void:
	if not moved.is_empty():
		Core.move_ui_state(String(moved["from"]), String(moved["to"]))
		_strip.worktree_moved(String(moved["from"]), String(moved["to"]))
		if bool(pending["shown"]):
			show_worktree(String(moved["to"]))
	elif bool(pending["shown"]):
		show_worktree(String(pending["from"]))


## Missing worktree `from` was found at `to`: its UI state and unsaved edits
## follow, and the missing panel shows it at its new folder.
func _on_worktree_located(from: String, to: String) -> void:
	var old: WorktreeView = view_for(from)
	var kept: bool = old != null and _gone.has(old)
	if kept:
		old.save_views()
		_gone.erase(old)
	Core.move_ui_state(from, to)
	_strip.worktree_moved(from, to)
	var shown: String = String(_missing.get("path", _missing_left))
	var show_it: bool = not shown.is_empty() and Paths.same(shown, from)
	if show_it:
		_hide_missing()
	if kept and Paths.same(from, to):
		# Back where it was.
		old.session.refresh()
	elif kept:
		_views.erase(old)
		old.hide()
		_take_edits(old, to)
	if show_it:
		show_worktree(to)
	else:
		_refresh_strip()


## Opens the worktree found at `to` and hands it the unsaved edits of `old`,
## its view at the folder it left, which then closes.
func _take_edits(old: WorktreeView, to: String) -> void:
	var v: WorktreeView = view_for(to)
	if v == null:
		var opened: RepoSession = Core.open_session(to)
		if opened == null:
			# Can't be read there: still missing, with its edits.
			_views.append(old)
			_gone.append(old)
			notice.emit("Cannot open the worktree", L10n.runtime_error(Core.start_error()))
			return
		v = _add_view(opened)
		v.hide()
	var until: int = Time.get_ticks_msec() + OPEN_MSEC
	while is_instance_valid(v) and not v.session.is_ready() and Time.get_ticks_msec() < until:
		await get_tree().process_frame
	if is_instance_valid(v) and old.session.move_drafts_to(v.session.repo_path()):
		_disconnect(old)
		Core.close_session(old.session)
		old.queue_free()
	else:
		_views.append(old)
		_gone.append(old)
	_refresh_strip()


func _refresh_strip() -> void:
	if _active == null or not is_node_ready():
		return
	# A folder put back where it was is a worktree like the others again.
	for v: WorktreeView in _gone.duplicate():
		if not v.session.is_missing():
			_gone.erase(v)
	var list: Array[Dictionary] = worktrees()
	# The missing worktree was deleted or found: back to the view.
	if not _missing.is_empty() and not list.is_empty() \
			and not bool(_listed(String(_missing["path"])).get("prunable", false)):
		_missing_left = String(_missing["path"])
		_hide_missing()
	var unread: bool = list.is_empty()
	# The strip shows only with linked worktrees (missing ones too); until
	# they are read it stays hidden, so most tabs never flash it. While it is
	# hidden the header's New worktree icon stands in for it.
	var shown: bool = not unread and WorktreeStrip.needed(list)
	_strip.visible = shown
	for v: WorktreeView in _views:
		v.set_new_worktree_shown(not unread and not shown)
		v.set_under_strip(shown)
	if unread:
		# Not read yet: show the selected worktree alone.
		list.append(_unread_worktree(_active))
	_strip.order_key = "" if unread else key()
	_strip.show_worktrees(list, String(_missing["path"]) if not _missing.is_empty() else _active.worktree_path())


## A worktree's menu at a screen position, over `host` when it comes from a
## popup list.
func _on_chip_menu(wt: Dictionary, at_position: Vector2, host: Window = null) -> void:
	if _active == null:
		return
	var ref: Dictionary = worktree_ref(wt)
	if host != null:
		_active.show_ref_menu_over(host, ref, at_position)
	else:
		_active.show_ref_menu(ref, at_position)


## Delete in the worktree list: the worktree's Delete…, when it can run (not
## on the main worktree).
func _on_list_delete(wt: Dictionary) -> void:
	if _active == null:
		return
	var on_worktree: Callable = _active.ref_scope(worktree_ref(wt))
	if not bool(on_worktree.call(func() -> bool: return Actions.is_enabled(&"worktree.remove"))):
		return
	_strip.all_list().hide()
	on_worktree.call(func() -> bool: return Actions.run_action(&"worktree.remove"))


## The selected worktree as a menu target (see `worktree_ref`): what the menu
## bar's Worktree items act on. {} before the worktrees are read.
func current_worktree_ref() -> Dictionary:
	if _active == null:
		return {}
	if not _missing.is_empty():
		return worktree_ref(_missing)
	for wt: Dictionary in worktrees():
		if String(wt["path"]) == _active.worktree_path():
			return worktree_ref(wt)
	return {}


## A worktree of `worktrees()` as the target of its menu's actions.
static func worktree_ref(wt: Dictionary) -> Dictionary:
	return {
		"type": "worktree",
		"name": "worktree:" + String(wt["path"]),
		"short": String(wt["name"]),
		"path": String(wt["path"]),
		"commit": String(wt["head"]),
		"is_head": bool(wt["is_current"]),
		"is_main": bool(wt["is_main"]),
		"locked": bool(wt["locked"]),
		"unlisted": bool(wt.get("unlisted", false)),
		"prunable": bool(wt["prunable"]),
		"branch": String(wt["branch"]),
		"detached": bool(wt["detached"]),
		"changed": maxi(0, int(wt["changed"])),
		"upstream": "",
		"finished": StatusMarker.is_finished(wt),
	}
