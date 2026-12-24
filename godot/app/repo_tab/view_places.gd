class_name ViewPlaces
extends RefCounted
## Where a worktree view is, for Back and Forward (docs/UX.md): what tells
## the place on screen from the others (`spot`), all it takes to show it
## again (`here`), and showing one (`go_to`). Each view knows its own part
## (`place_key`, `place`, `show_place`); the caret and scroll of the diffs of
## Changes, History, Compare and Shelves are kept here.

## How long what a place shows may take to load before it is left as it is (ms).
const RETURN_MSEC: int = 3000

## The worktree view this belongs to.
var _view: WorktreeView = null
## The place being returned to, until it shows: the answer meanwhile.
var _returning: Dictionary = {}
## Counts the returns, so that a newer one ends the wait of the one before.
var _return: int = 0
## The return whose card was asked for its line (All files mode).
var _asked: int = 0


func _init(view: WorktreeView) -> void:
	_view = view


## `{worktree, view, key}` of the place on screen, or empty while nothing
## worth returning to shows.
func spot() -> Dictionary:
	if _view.session == null or not _view.session.is_ready():
		return {}
	if not _returning.is_empty() and String(_returning["view"]) == WorktreeView.VIEW_IDS[_view.view]:
		return {"worktree": _returning["worktree"], "view": _returning["view"], "key": _returning["key"]}
	var parts: PackedStringArray = PackedStringArray([_view_key()])
	var at: Dictionary = _diff_place()
	if not at.is_empty():
		parts.append("%s:%d" % ["old" if bool(at["old"]) else "new", int(at["line"])])
	return {"worktree": _view.worktree_path(), "view": WorktreeView.VIEW_IDS[_view.view], "key": "|".join(parts)}


## `spot()` with the `state` that `go_to` takes: `{shown (the view's own),
## at (`_diff_place`), panel (the content with the keyboard), in_text (the
## diff has it)}`, the last three only when there is one.
func here() -> Dictionary:
	var out: Dictionary = spot()
	if out.is_empty():
		return out
	if not _returning.is_empty() and String(_returning["view"]) == String(out["view"]):
		return _returning.duplicate()
	var state: Dictionary = {"shown": _view_state()}
	var at: Dictionary = _diff_place()
	if not at.is_empty():
		state["at"] = at
	var panel: StringName = _view.focused_panel()
	var diff: DiffView = _view.focused_diff()
	if not panel.is_empty():
		state["panel"] = panel
	elif diff != null and diff.has_focus():
		state["in_text"] = true
	out["state"] = state
	return out


## Shows `place` (`here()`), in a view opened again when it was closed. What
## is still loading takes its caret and scroll once it is there.
func go_to(place: Dictionary) -> void:
	var which: WorktreeView.View = _view_of(place)
	var shown: Dictionary = place["state"]["shown"]
	_return += 1
	_returning = place
	_view.steps.quietly(func() -> void: _show(which, shown))
	_settle(_return, which, place)


## Whether what `go_to` showed has loaded, for tests.
func has_settled() -> bool:
	return _returning.is_empty()


## Whether `place` can't be shown any more: its commit left the history, its
## shelf is gone, or its file is not in the version it was shown in.
func is_gone(place: Dictionary) -> bool:
	if _view.session == null or not _view.session.is_ready():
		return false
	var state: Dictionary = place["state"]["shown"]
	match _view_of(place):
		WorktreeView.View.HISTORY:
			return _view.history().lacks_place(state)
		WorktreeView.View.SHELVES:
			return _view.changes().lacks_shelf(String(state.get("shelf", "")))
		WorktreeView.View.FILES:
			return _view.files_view().lacks_place(state)
	return false


static func _view_of(place: Dictionary) -> WorktreeView.View:
	for each: WorktreeView.View in WorktreeView.VIEW_IDS:
		if WorktreeView.VIEW_IDS[each] == String(place["view"]):
			return each
	return WorktreeView.View.CHANGES


func _view_key() -> String:
	match _view.view:
		WorktreeView.View.HISTORY:
			return _view.history().place_key()
		WorktreeView.View.CHANGES:
			return _view.changes().current_path()
		WorktreeView.View.SHELVES:
			return "%s|%s" % [_view.changes().selected_shelf().get("oid", ""), _view.changes().selected_shelf_file()]
		WorktreeView.View.COMPARE:
			return _view.compare().place_key()
		WorktreeView.View.FILE:
			return _view.file_view().place_key()
		WorktreeView.View.SEARCH:
			return _view.search().place_key()
		WorktreeView.View.FILES:
			return _view.files_view().place_key()
	return ""


func _view_state() -> Dictionary:
	match _view.view:
		WorktreeView.View.HISTORY:
			return _view.history().place()
		WorktreeView.View.CHANGES:
			return {"file": _view.changes().current_path()}
		WorktreeView.View.SHELVES:
			return {"shelf": String(_view.changes().selected_shelf().get("oid", "")),
				"file": _view.changes().selected_shelf_file()}
		WorktreeView.View.COMPARE:
			return _view.compare().saved_state()
		WorktreeView.View.FILE:
			return _view.file_view().place()
		WorktreeView.View.SEARCH:
			return _view.search().place()
		WorktreeView.View.FILES:
			return _view.files_view().place()
	return {}


func _show(which: WorktreeView.View, state: Dictionary) -> void:
	# What the view was left with at the last quit gives way to the place.
	_view.take_back(which)
	match which:
		WorktreeView.View.HISTORY:
			_view.show_view(which)
			_view.history().show_place(state)
		WorktreeView.View.CHANGES:
			_view.show_view(which)
			if String(state["file"]) != _view.changes().current_path():
				_view.changes().reveal_path(String(state["file"]))
		WorktreeView.View.SHELVES:
			_view.show_view(which)
			_view.changes().show_shelf_file(String(state["shelf"]), String(state["file"]))
		WorktreeView.View.COMPARE:
			_view.compare().show_place(state)
			_view.show_view(which)
		WorktreeView.View.FILE:
			_view.file_view().show_place(state)
			_view.show_view(which)
		WorktreeView.View.SEARCH:
			_view.search().show_place(state)
			_view.show_view(which)
		WorktreeView.View.FILES:
			_view.files_view().show_place(state)
			_view.show_view(which)


## Waits for what `place` shows, then puts the diff's caret and scroll back.
func _settle(turn: int, which: WorktreeView.View, place: Dictionary) -> void:
	var state: Dictionary = place["state"]
	var until: int = Time.get_ticks_msec() + RETURN_MSEC
	# The keys and buttons of Back itself are still down at first.
	var released: bool = false
	while Time.get_ticks_msec() < until:
		if _has_arrived(which, state):
			if state.has("panel"):
				_view.focus_panel(state["panel"])
			elif state.has("in_text"):
				_view.focused_diff().grab_focus()
			break
		await _view.get_tree().process_frame
		if turn != _return or not is_instance_valid(_view):
			return
		var pressed: bool = Input.is_anything_pressed()
		released = released or not pressed
		# Someone who goes on meanwhile is not pulled back.
		if _view.view != which or (released and pressed and not _goes_on()):
			break
	_returning = {}


## Whether what is pressed is Back or Forward again (Alt, a side button).
static func _goes_on() -> bool:
	return Input.is_key_pressed(KEY_ALT) or Input.is_mouse_button_pressed(MOUSE_BUTTON_XBUTTON1) \
			or Input.is_mouse_button_pressed(MOUSE_BUTTON_XBUTTON2)


func _has_arrived(which: WorktreeView.View, state: Dictionary) -> bool:
	if not _view.session.is_ready():
		return false
	match which:
		WorktreeView.View.HISTORY:
			if _view.history().details().commit_oid() != String(state["shown"]["oid"]):
				return false
		WorktreeView.View.COMPARE:
			if _view.compare().is_restoring():
				return false
		WorktreeView.View.FILES:
			return not _view.files_view().is_returning()
		WorktreeView.View.FILE, WorktreeView.View.SEARCH:
			var text: DiffView = _view.focused_diff()
			return not state.has("in_text") or (text.is_visible_in_tree() and text.row_count() > 0)
	return not state.has("at") or _put_back(which, state["at"])


## The caret and scroll of the diff on screen, in a view of diffs: `{path,
## oid (the commit whose diff it is), line, old (the caret's line, in the old
## version when it is a removed one; 0 without one), offset (of the caret's
## row in the view), top (the scroll)}`; empty without a text diff.
func _diff_place() -> Dictionary:
	if not _view.view in WorktreeView.DIFF_VIEWS:
		return {}
	var diff: DiffView = _view.focused_diff()
	var panel: DiffPanel = DiffPanel.of(diff) if diff != null else null
	if panel == null or not diff.is_visible_in_tree() or diff.row_count() == 0:
		return {}
	var out: Dictionary = {"path": panel.shown_path(), "oid": String(panel.diff_info().get("oid", "")), "line": 0,
		"old": false, "offset": 0.0, "top": diff.scroll_offset()}
	if diff.cursor >= 0:
		var data: Dictionary = diff.row_data(diff.cursor)
		out["line"] = WorktreeView.side_line(data, "new")
		if int(out["line"]) == 0:
			out["line"] = WorktreeView.side_line(data, "old")
			out["old"] = int(out["line"]) > 0
		out["offset"] = diff.row_top(diff.cursor) - diff.scroll_offset()
	return out


## Puts the caret and scroll `at` (`_diff_place`) back; false while the diff
## on screen is another one.
func _put_back(which: WorktreeView.View, at: Dictionary) -> bool:
	var line: int = int(at["line"])
	if _view.shows_cards():
		# A card scrolls with the others: its line goes to the middle.
		var now: Dictionary = _diff_place()
		if line == 0 or (now.get("path") == at["path"] and now["line"] == line and now["old"] == at["old"]):
			return true
		if _asked != _return and _view.show_diff_line(which, String(at["path"]), line, bool(at["old"])):
			_asked = _return
		return false
	var diff: DiffView = _view.focused_diff()
	var panel: DiffPanel = DiffPanel.of(diff) if diff != null else null
	if panel == null or not diff.is_visible_in_tree() or diff.row_count() == 0:
		return false
	var info: Dictionary = panel.diff_info()
	if panel.shown_path() != String(at["path"]) or String(info.get("state", "")) != "ready" \
			or String(info.get("oid", "")) != String(at["oid"]):
		return false
	if line > 0:
		var row: int = WorktreeView.row_of_line(diff, line, bool(at["old"]))
		diff.select_only(row)
		diff.set_scroll_offset(diff.row_top(row) - float(at["offset"]))
	else:
		diff.set_scroll_offset(float(at["top"]))
	return true
