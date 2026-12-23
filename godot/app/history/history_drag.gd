class_name HistoryDrag
extends Node
## Drag and drop in History's commit list (UX.md Drag and drop): the
## selected commits onto the gap between two commits (moves them there), onto
## a commit (squashes them into it) or onto a branch's label (cherry-picks
## them), and a ref's label onto a branch's (merges it).
##
## The dragged card says what the drop does, or why it can't, on its second
## line; the list draws a bar in the gap, or an outline around the commit or
## the label. What a gap means and whether an edit can run comes from the
## core (`RepoSession.arrange_gap`, `arrange_check`). Near the list's top or
## bottom edge a drag scrolls it. A child of its `CommitList`.

## Commits (`{hash, subject}`, newest first) were dropped: `place` is
## `above`, `below` or `into` commit `target` (`{hash, subject}`).
signal arrange_dropped(commits: Array[Dictionary], place: String, target: Dictionary)
## Commits (oldest first) were dropped on branch `onto`'s label
## (`{name, short, kind, is_head, worktree}`).
signal pick_dropped(commits: Array[Dictionary], onto: Dictionary)
## A ref's label was dropped on branch `onto`'s.
signal merge_dropped(source: Dictionary, onto: Dictionary)

const THEME_TYPE: StringName = &"HistoryDrag"
const KIND: String = "history"
## More commits than can be edited at once are not dragged.
const MAX_COMMITS: int = 1000
## The parts of a row, from its top and bottom, that mean the gap beside it.
const GAP_PART: float = 0.3
## Pixels per second the list scrolls at its edge.
const SCROLL_SPEED: float = 900.0
## How often a drop that is blocked is worked out again.
const RECHECK_MSEC: int = 250
## Subjects on the card are cut at this many characters.
const SUBJECT_LIMIT: int = 36


## What a drop at the pointer does.
class Drop:
	extends RefCounted
	## `move`, `squash`, `pick` or `merge`; "" for nothing.
	var action: String = ""
	## The card's second line, and whether it says why nothing happens.
	var text: String = ""
	var blocked: bool = false
	## `above`, `below` or `into`, and the commit it is about.
	var place: String = ""
	var target: Dictionary = {}
	## The branch dropped on.
	var onto: Dictionary = {}
	## Where the list draws it: the gap above this row, the row, or the
	## label with this ref name on that row.
	var gap: int = -1
	var row: int = -1
	var label: String = ""


const ICONS: Dictionary[String, StringName] = {
	"move": &"Swap", "squash": &"GitSquash", "pick": &"GitCherryPick", "merge": &"GitMerge",
}
## The action whose gate (`ActionRegistry.Action.gate`) a drop follows.
const GATES: Dictionary[String, StringName] = {
	"move": &"commit.move_up", "squash": &"commit.squash", "pick": &"commit.cherry_pick", "merge": &"branch.merge",
}

## Returns why no drop can run now (translated), or "".
var block: Callable = Callable()

var _list: CommitList = null
var _data: Dictionary = {}
var _drop: Drop = Drop.new()
## What `_drop` was worked out for: `[row, zone, label, commit]`.
var _drop_key: Array = []
var _drop_msec: int = 0
## Where the pointer is, in the window (from its motion: Godot gives a drop
## the OS cursor's place, which pushed events in tests don't move).
var _pointer: Vector2 = Vector2.ZERO
## The preview: a holder at the pointer with the card beside it.
var _card: PanelContainer = null
var _hint: HBoxContainer = null
var _hint_icon: TextureRect = null
var _hint_label: Label = null


func _init(list: CommitList) -> void:
	_list = list


func _ready() -> void:
	# On only while something is dragged (Escape is anyone's otherwise).
	set_process(false)
	set_process_input(false)


# --- The list's drag and drop --------------------------------------------------

## The drag data for a press at `at` (in the list), or null when nothing
## there can be dragged: a ref's label, else the selected commits.
func begin(at: Vector2) -> Variant:
	var row: int = _list.row_at(at)
	if row < 0 or _list.session == null or _list.more_at(row, at) and _list.label_at(row, at).is_empty():
		return null
	var label: Dictionary = _list.label_at(row, at)
	var text: String = ""
	var icon: StringName = &"GitCommit"
	if not label.is_empty():
		_data = {"kind": KIND, "ref": label}
		text = String(label["short"])
		icon = &"GitTag" if String(label["kind"]) == "tag" else &"GitBranch"
	else:
		var commits: Array[Dictionary] = _commits(row)
		if commits.is_empty():
			return null
		_data = {"kind": KIND, "commits": commits}
		text = tr("%d commits") % commits.size() if commits.size() > 1 else _subject(commits[0])
	_drop = Drop.new()
	_drop_key = []
	_pointer = _list.get_global_transform_with_canvas() * at
	_list.set_drag_preview(_build_card(icon, text))
	set_process(true)
	set_process_input(true)
	return _data


## Whether `data` can drop where the pointer is; shows what it would do.
func hover(data: Variant) -> bool:
	if not is_dragging(data):
		return false
	_show(_at())
	return can_drop()


## Runs the drop of `data` where the pointer is.
func drop(data: Variant) -> void:
	if not is_dragging(data):
		return
	_show(_at())
	var now: Drop = _drop
	var dragged: Dictionary = _data
	_clear()
	if now.action.is_empty() or now.blocked:
		return
	match now.action:
		"move", "squash":
			arrange_dropped.emit(dragged["commits"], now.place, now.target)
		"pick":
			var oldest_first: Array[Dictionary] = (dragged["commits"] as Array[Dictionary]).duplicate()
			oldest_first.reverse()
			pick_dropped.emit(oldest_first, now.onto)
		"merge":
			merge_dropped.emit(dragged["ref"], now.onto)


## Whether `data` is this list's drag.
func is_dragging(data: Variant) -> bool:
	return data is Dictionary and not _data.is_empty() and is_same(data, _data)


func can_drop() -> bool:
	return not _drop.action.is_empty() and not _drop.blocked


## What a drop does now (tests and screenshots).
func current() -> Drop:
	return _drop


## The card's second line, or "" (tests and screenshots).
func hint() -> String:
	return _drop.text


## Draws the bar or outline of the drop on the list, over its rows.
func draw() -> void:
	if not can_drop():
		return
	var color: Color = _list.get_theme_color(&"drop_color", THEME_TYPE)
	var width: float = float(_list.get_theme_constant(&"drop_width", THEME_TYPE))
	var right: float = _list.content_width()
	if _drop.gap >= 0:
		var y: float = _list.row_top(_drop.gap) - _list.scroll_offset()
		y = clampf(y - width * 0.5, 0.0, _list.size.y - width)
		_list.draw_rect(Rect2(0.0, y, right, width), color)
		return
	var box: StyleBox = _list.get_theme_stylebox(&"target", THEME_TYPE)
	if not _drop.label.is_empty():
		for hit: Array in _list.chip_rects(_drop.row):
			var labels: Array = [hit[1].get("label", {})] if (hit[1] as Dictionary).has("label") else hit[1]["labels"]
			if labels.size() == 1 and String(RefChip.ref_target(labels[0])["name"]) == _drop.label:
				_list.draw_style_box(box, (hit[0] as Rect2).grow(width))
		return
	var top: float = _list.row_top(_drop.row) - _list.scroll_offset()
	_list.draw_style_box(box, Rect2(0.0, top, right, _list.row_extent(_drop.row)))


# --- What a drop means -----------------------------------------------------------

func _show(at: Vector2) -> void:
	var row: int = _list.row_at(at)
	var label: Dictionary = _list.label_at(row, at) if row >= 0 else {}
	var zone: int = 0
	if row >= 0:
		var part: float = (at.y + _list.scroll_offset() - _list.row_top(row)) / _list.row_extent(row)
		zone = -1 if part < GAP_PART else 1 if part > 1.0 - GAP_PART else 0
	elif at.y >= 0.0 and _list.row_count() > 0 and Rect2(Vector2.ZERO, _list.size).has_point(at):
		# Under the last row.
		row = _list.row_count() - 1
		zone = 1
	var key: Array = [row, zone, String(label.get("name", "")), _list.hash_at(row)]
	# Why nothing can drop can pass: history finishing to load, an operation.
	var now: int = Time.get_ticks_msec()
	if key == _drop_key and not (_drop.blocked and now - _drop_msec > RECHECK_MSEC):
		return
	_drop_msec = now
	_drop_key = key
	_drop = _work_out(row, zone, label)
	_show_hint()
	_list.queue_redraw()


func _work_out(row: int, zone: int, label: Dictionary) -> Drop:
	var out: Drop = _on_ref_drag(row, label) if _data.has("ref") else _on_commit_drag(row, zone, label)
	if out.action.is_empty() or out.blocked:
		return out
	var why: String = String(block.call()) if block.is_valid() else ""
	if why.is_empty() and ActionRegistry.Action.gate.is_valid():
		why = tr(String(ActionRegistry.Action.gate.call(GATES[out.action])))
	return _blocked(why) if not why.is_empty() else out


func _on_ref_drag(row: int, label: Dictionary) -> Drop:
	var source: Dictionary = _data["ref"]
	if label.is_empty() or String(label["name"]) == String(source["name"]):
		var idle: Drop = Drop.new()
		idle.text = tr("Drop on a branch to merge")
		return idle
	if String(label["kind"]) != "branch":
		return _blocked(tr("Not a local branch"))
	var out: Drop = _on_label("merge", row, label)
	out.text = _branch_text(out.onto, "Merge into %s", "Switch to %s and merge", "Go to %s's worktree and merge")
	return out


func _on_commit_drag(row: int, zone: int, label: Dictionary) -> Drop:
	var commits: Array[Dictionary] = _data["commits"]
	if row < 0:
		return Drop.new()
	var all_here: bool = commits.all(func(c: Dictionary) -> bool: return bool(c["in_head"]))
	# On the current branch's own label its commits get what the row does.
	if not label.is_empty() and not (bool(label["is_head"]) and all_here):
		if String(label["kind"]) != "branch":
			return _blocked(tr("Not a local branch"))
		if commits.size() > 1 and commits.any(func(c: Dictionary) -> bool: return bool(c["merge"])):
			return _blocked(tr("Cherry-pick a merge commit alone"))
		var out: Drop = _on_label("pick", row, label)
		out.text = _branch_text(out.onto, "Cherry-pick onto %s", "Switch to %s and cherry-pick",
				"Go to %s's worktree and cherry-pick")
		return out
	if not all_here:
		return _blocked(_not_here())
	return _into(row) if zone == 0 else _between(row if zone < 0 else row + 1)


## The commits squashed into `row`'s.
func _into(row: int) -> Drop:
	var data: Dictionary = _list.row_data(row)
	var oid: String = String(data.get("hash", ""))
	# Back on the dragged commits: nothing to do, and nothing to explain.
	if oid.is_empty() or (_data["commits"] as Array[Dictionary]).any(
			func(c: Dictionary) -> bool: return String(c["hash"]) == oid):
		return Drop.new()
	if not bool(data.get("in_head", true)):
		return _blocked(_not_here())
	var out: Drop = _arranged("squash", "into", {"hash": oid, "subject": String(data.get("subject", ""))})
	out.row = row
	return out


## The commits moved to the gap above `row`.
func _between(row: int) -> Drop:
	var spot: Dictionary = _list.session.arrange_gap(row)
	if not spot.has("place"):
		return _blocked(tr(RepoOps.rewrite_block(String(spot.get("reason", "")))))
	var target: Dictionary = {"hash": String(spot["target"]), "subject": String(spot["subject"])}
	var out: Drop = _arranged("move", String(spot["place"]), target)
	out.gap = row
	return out


func _arranged(action: String, place: String, target: Dictionary) -> Drop:
	var oids: PackedStringArray = RepoOps.oids_of(_data["commits"])
	var check: Dictionary = _list.session.arrange_check(oids, place, String(target["hash"]))
	if not bool(check.get("ok", false)):
		var reason: String = String(check.get("reason", ""))
		return Drop.new() if reason == "unchanged" else _blocked(tr(RepoOps.rewrite_block(reason)))
	var out: Drop = Drop.new()
	out.action = action
	out.place = place
	out.target = target
	var texts: Dictionary[String, String] = {
		"above": "Move above “%s”", "below": "Move below “%s”", "into": "Squash into “%s”",
	}
	out.text = tr(texts[place]) % _subject(target)
	return out


func _on_label(action: String, row: int, label: Dictionary) -> Drop:
	var out: Drop = Drop.new()
	out.action = action
	out.row = row
	out.label = String(label["name"])
	out.onto = label.duplicate()
	out.onto["worktree"] = ""
	for ref: Dictionary in _list.session.branch_refs():
		if String(ref["name"]) == out.label:
			out.onto["worktree"] = String(ref["worktree"])
	return out


## `here`, `switch` or `away` (translated, with the branch's name) as `onto`
## is checked out here, nowhere, or in another worktree.
func _branch_text(onto: Dictionary, here: String, switch: String, away: String) -> String:
	var text: String = here
	if not bool(onto["is_head"]):
		text = away if not String(onto["worktree"]).is_empty() else switch
	return tr(text) % String(onto["short"]) + "…"


func _blocked(why: String) -> Drop:
	var out: Drop = Drop.new()
	out.blocked = true
	out.text = why
	return out


func _not_here() -> String:
	var branch: String = _list.session.current_branch()
	return tr("Not on %s") % branch if not branch.is_empty() else tr("No branch checked out")


static func _subject(commit: Dictionary) -> String:
	return ShortHash.subject(String(commit["subject"]), String(commit["hash"]), SUBJECT_LIMIT) \
			.trim_prefix("“").trim_suffix("”")


## The selected commits when `row` is one of them, else `row`'s: `{hash,
## subject, in_head, merge}`, newest first.
func _commits(row: int) -> Array[Dictionary]:
	var rows: PackedInt32Array = _list.selected_rows() if _list.is_selected(row) else PackedInt32Array([row])
	return _list.commits_at(rows) if rows.size() <= MAX_COMMITS else ([] as Array[Dictionary])


# --- The card --------------------------------------------------------------------

func _build_card(icon: StringName, text: String) -> Control:
	var holder: Control = Control.new()
	holder.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_card = PanelContainer.new()
	_card.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_card.theme_type_variation = &"HistoryDragCard"
	holder.add_child(_card)
	var lines: VBoxContainer = VBoxContainer.new()
	lines.theme_type_variation = &"HistoryDragLines"
	_card.add_child(lines)
	var title: HBoxContainer = HBoxContainer.new()
	title.add_child(_icon(icon))
	var name_label: Label = Label.new()
	name_label.text = text
	name_label.auto_translate_mode = Node.AUTO_TRANSLATE_MODE_DISABLED
	title.add_child(name_label)
	lines.add_child(title)
	_hint = HBoxContainer.new()
	_hint_icon = _icon(&"Swap")
	_hint.add_child(_hint_icon)
	_hint_label = Label.new()
	_hint_label.auto_translate_mode = Node.AUTO_TRANSLATE_MODE_DISABLED
	_hint.add_child(_hint_label)
	lines.add_child(_hint)
	_show_hint()
	return holder


func _icon(icon: StringName) -> TextureRect:
	var rect: TextureRect = TextureRect.new()
	var side: float = float(_list.get_theme_constant(&"icon_size", THEME_TYPE))
	rect.texture = AppTheme.icon(icon)
	rect.custom_minimum_size = Vector2(side, side)
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	return rect


func _show_hint() -> void:
	if not is_instance_valid(_hint):
		return
	_hint.visible = not _drop.text.is_empty()
	_hint_label.text = _drop.text
	var tone: StringName = &"HistoryDragHint"
	if _drop.blocked:
		tone = &"HistoryDragBlocked"
	elif _drop.action.is_empty():
		tone = &"HistoryDragIdle"
	_hint_label.theme_type_variation = tone
	_hint_icon.visible = _drop.blocked or not _drop.action.is_empty()
	_hint_icon.texture = AppTheme.icon(&"StatusWarning" if _drop.blocked else ICONS.get(_drop.action, &"Swap"))
	_card.reset_size()
	_place_card()


## Beside the pointer, on its other side near the window's edges.
func _place_card() -> void:
	if not is_instance_valid(_card) or not _card.is_inside_tree():
		return
	var offset: float = float(_list.get_theme_constant(&"card_offset", THEME_TYPE))
	var room: Vector2 = _list.get_viewport_rect().size - _pointer
	_card.position = Vector2(
			offset if room.x >= _card.size.x + offset else -_card.size.x - offset * 0.5,
			offset if room.y >= _card.size.y + offset else -_card.size.y - offset * 0.5)


func _clear() -> void:
	_data = {}
	_drop = Drop.new()
	_drop_key = []
	_card = null
	_hint = null
	_hint_icon = null
	_hint_label = null
	set_process(false)
	set_process_input(false)
	_list.queue_redraw()


func _notification(what: int) -> void:
	# Dropped elsewhere or cancelled (Escape).
	if what == NOTIFICATION_DRAG_END and not _data.is_empty():
		_clear()


func _input(event: InputEvent) -> void:
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion != null:
		_pointer = motion.position
	elif event.is_action_pressed(&"ui_cancel"):
		get_viewport().set_input_as_handled()
		get_viewport().gui_cancel_drag()


## The pointer in the list.
func _at() -> Vector2:
	return _list.get_global_transform_with_canvas().affine_inverse() * _pointer


## Scrolls the list near its edges and keeps the drop with the pointer.
func _process(delta: float) -> void:
	_place_card()
	var at: Vector2 = _at()
	if not Rect2(Vector2.ZERO, _list.size).has_point(at):
		if not _drop.text.is_empty() or can_drop():
			_drop = Drop.new()
			_drop_key = []
			_show_hint()
			_list.queue_redraw()
		return
	var step: float = scroll_step(at.y, _list.size.y, delta)
	if step != 0.0:
		_list.scroll_by(Vector2(0.0, step))
	# The rows can have moved under the pointer: the wheel, a refresh.
	_show(at)


## How far the list scrolls this frame with the pointer at `y` of `height`:
## faster nearer an edge, 0 away from both.
func scroll_step(y: float, height: float, delta: float) -> float:
	var edge: float = float(_list.get_theme_constant(&"scroll_edge", THEME_TYPE))
	if edge <= 0.0:
		return 0.0
	if y < edge:
		return -SCROLL_SPEED * delta * (1.0 - maxf(y, 0.0) / edge)
	if y > height - edge:
		return SCROLL_SPEED * delta * (1.0 - maxf(height - y, 0.0) / edge)
	return 0.0
