class_name StackBar
extends VBoxContainer
## The stack bar over History and Changes (docs/STACKS.md):
## while the worktree's branch is in a stack, a row with the stack icon and
## `main › feat-a › feat-b › feat-c` chips (`StackChip`: the current one
## outlined, the commits each adds, a merged badge, an amber mark when out of
## date, `+N` after a fork), wrapping when narrow, and ⋯ for the Stack
## actions. Under it, in its own row: "feat-a was merged" with Restack and ×
## (once per merge, remembered) in the worktrees of branches above a merged
## one, "Restack paused at feat-b" with Show in the repository's other
## worktrees while a Restack waits on conflicts there, and after a Restack
## that ended here the undo strip: "Restacked 3 branches onto main" with
## Delete <merged branch> (Delete merged ▾ for several), Undo and × (until
## a branch moves on). One of the three at a time: the undo strip, else the
## paused note, else the merged strip; a merge the last Restack took out of
## the stack never shows its strip again. The row shows without the bar when
## the branch is in no stack. Reads `RepoSession.stack()`, `restack_paused()`
## and `last_restack()`; nothing runs by itself.

## A chip asks for `branch`'s menu (the base's too).
signal branch_menu_requested(branch: String, at_position: Vector2)
## The `+N` chip asks for the menu of the branches it stands for.
signal fork_menu_requested(branches: PackedStringArray, at_position: Vector2)
## ⋯ asks for the Stack actions of the worktree's branch.
signal stack_menu_requested(at_position: Vector2)
## Show on the paused note: the worktree where the Restack waits.
signal worktree_requested(path: String)
## Undo on the undo strip: put back what Restack job `job` moved.
signal undo_requested(job: int)
## Delete on the undo strip: delete merged `branch` (and its worktree).
signal delete_requested(branch: String)

## Where × on the merged strip is remembered (`Core.repo_ui_state` of the
## main worktree), by merged branch and tip.
const STRIP_STATE: String = "stack_strip_kept/"

var session: RepoSession = null:
	set = set_session
## Whether the shown view has the bar (History and Changes do).
var allowed: bool = true:
	set(value):
		allowed = value
		refresh()

var _bar: PanelContainer = PanelContainer.new()
var _icon: TextureRect = TextureRect.new()
var _flow: ChipFlow = ChipFlow.new()
var _more: Button = Button.new()
var _strip: PanelContainer = PanelContainer.new()
var _strip_icon: TextureRect = TextureRect.new()
var _strip_label: Label = Label.new()
var _restack: Button = Button.new()
var _close: Button = Button.new()
var _note: PanelContainer = PanelContainer.new()
var _note_icon: TextureRect = TextureRect.new()
var _note_label: Label = Label.new()
var _show: Button = Button.new()
var _undo: PanelContainer = PanelContainer.new()
var _undo_icon: TextureRect = TextureRect.new()
var _undo_label: Label = Label.new()
var _delete: Button = Button.new()
var _delete_menu: PopupMenu = PopupMenu.new()
var _undo_button: Button = Button.new()
var _undo_close: Button = Button.new()
var _stack: Dictionary = {}
var _paused: Dictionary = {}
## The newest Restack that ended here (`RepoSession.last_restack`), and the
## jobs whose undo strip × closed.
var _last: Dictionary = {}
var _closed: Dictionary[int, bool] = {}
## The merged branches the undo strip offers to delete.
var _deletable: PackedStringArray = PackedStringArray()
## The merged member the strip names, `{branch, tip}`.
var _strip_member: Dictionary = {}


func _ready() -> void:
	add_theme_constant_override(&"separation", 0)
	_bar.theme_type_variation = &"StackBar"
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"StackBarRow"
	_bar.add_child(row)
	_icon.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_icon.tooltip_text = tr("Stack")
	row.add_child(_icon)
	_flow.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_flow.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	row.add_child(_flow)
	_more.theme_type_variation = &"SmallIconButton"
	_more.focus_mode = Control.FOCUS_NONE
	_more.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_more.pressed.connect(func() -> void:
		stack_menu_requested.emit(_more.get_screen_position() + Vector2(0.0, _more.size.y)))
	row.add_child(_more)
	add_child(_bar)
	_strip.theme_type_variation = &"StackStrip"
	_strip.add_child(_line(_strip_icon, _strip_label, [_restack, _close]))
	_restack.pressed.connect(func() -> void: Actions.run_action(&"stack.restack", _restack))
	_close.theme_type_variation = &"SmallIconButton"
	_close.focus_mode = Control.FOCUS_NONE
	_close.pressed.connect(_dismiss_strip)
	add_child(_strip)
	_undo.theme_type_variation = &"StackNote"
	_undo.add_child(_line(_undo_icon, _undo_label, [_delete, _undo_button, _undo_close]))
	_delete.pressed.connect(_on_delete)
	_delete_menu.index_pressed.connect(func(index: int) -> void:
		if index < _deletable.size():
			delete_requested.emit(_deletable[index]))
	_delete.add_child(_delete_menu)
	_undo_button.pressed.connect(func() -> void:
		if not _last.is_empty():
			undo_requested.emit(int(_last["job"])))
	_undo_close.theme_type_variation = &"SmallIconButton"
	_undo_close.focus_mode = Control.FOCUS_NONE
	_undo_close.pressed.connect(func() -> void:
		if not _last.is_empty():
			_closed[int(_last["job"])] = true
		refresh())
	add_child(_undo)
	_note.theme_type_variation = &"StackNote"
	_note.add_child(_line(_note_icon, _note_label, [_show]))
	_show.pressed.connect(func() -> void:
		if not _paused.is_empty():
			worktree_requested.emit(String(_paused["worktree"])))
	add_child(_note)
	_apply_theme()
	refresh()


## An icon, a label and buttons, the buttons right after the text.
func _line(icon: TextureRect, label: Label, buttons: Array) -> HBoxContainer:
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"StackBarRow"
	icon.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	row.add_child(icon)
	label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	row.add_child(label)
	for button: Button in buttons:
		if button == _close or button == _undo_close:
			var spacer: Control = Control.new()
			spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
			row.add_child(spacer)
		button.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		row.add_child(button)
	if not (_close in buttons or _undo_close in buttons):
		var spacer: Control = Control.new()
		spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		row.add_child(spacer)
	return row


func set_session(value: RepoSession) -> void:
	if session != null:
		for sig: Signal in [session.stacks_changed, session.restack_paused_changed, session.refs_changed,
			session.head_changed]:
			if sig.is_connected(refresh):
				sig.disconnect(refresh)
		if session.opened.is_connected(_on_opened):
			session.opened.disconnect(_on_opened)
		if session.job_finished.is_connected(_on_job_finished):
			session.job_finished.disconnect(_on_job_finished)
	session = value
	if session == null:
		return
	for sig: Signal in [session.stacks_changed, session.restack_paused_changed, session.refs_changed,
			session.head_changed]:
		sig.connect(refresh)
	# A Restack or its undo ends here: the undo strip comes or goes.
	session.job_finished.connect(_on_job_finished)
	session.opened.connect(_on_opened)
	if session.is_ready():
		_on_opened()


## The stacks are read once the worktree opens, then kept fresh by the core.
func _on_opened() -> void:
	session.load_stacks()
	session.load_restack_paused()
	refresh()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_apply_theme()
	elif what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		refresh()


func _apply_theme() -> void:
	var side: float = float(get_theme_constant(&"icon_size", &"StackBar"))
	_icon.texture = AppTheme.tintable_icon(&"GitStack")
	_icon.custom_minimum_size = Vector2(side, side)
	_icon.modulate = get_theme_color(&"icon_color", &"StackBar")
	_more.icon = AppTheme.icon(&"More")
	_close.icon = AppTheme.icon(&"Close")
	_strip_icon.texture = AppTheme.tintable_icon(&"GitMerge")
	_strip_icon.modulate = get_theme_color(&"icon_color", &"StackStrip")
	_note_icon.texture = AppTheme.tintable_icon(&"GitRebase")
	_note_icon.modulate = get_theme_color(&"icon_color", &"StackNote")
	_undo_icon.texture = AppTheme.tintable_icon(&"GitStack")
	_undo_icon.modulate = get_theme_color(&"icon_color", &"StackNote")
	_undo_button.icon = AppTheme.icon(&"Undo")
	_delete.icon = AppTheme.icon(&"Remove")
	_undo_close.icon = AppTheme.icon(&"Close")


## Reads the stack and the paused Restack again and rebuilds the rows.
func refresh() -> void:
	if not is_node_ready():
		return
	_stack = session.stack() if session != null and session.is_ready() else {}
	_paused = session.restack_paused() if session != null and session.is_ready() else {}
	_last = session.last_restack() if session != null and session.is_ready() else {}
	_build_chips()
	_bar.visible = not _stack.is_empty()
	_more.tooltip_text = tr("Stack")
	_update_undo()
	_update_note()
	_update_strip()
	# One row at a time: the undo strip, else the paused note, else the
	# merged strip.
	_note.visible = _note.visible and not _undo.visible
	_strip.visible = _strip.visible and not _undo.visible and not _note.visible
	visible = allowed and (_bar.visible or _strip.visible or _note.visible or _undo.visible)


func _on_job_finished(_job: int, label: String, _ok: bool, _error: Dictionary) -> void:
	if label in ["restack", "continue restack", "undo restack"]:
		refresh()


## The undo strip's text: `count` branches restacked onto `onto`, or a
## Restack that `stopped` (aborted or blocked) after moving them.
static func undo_text_of(count: int, onto: String, stopped: bool) -> String:
	if stopped:
		return _t("Restack stopped: 1 branch moved") if count == 1 \
				else _t("Restack stopped: %d branches moved") % count
	return _t("Restacked 1 branch onto %s") % onto if count == 1 \
			else _t("Restacked %d branches onto %s") % [count, onto]


static func _t(text: String) -> String:
	return String(TranslationServer.translate(text))


## The undo strip of the newest Restack that ended here, while Undo can put
## it back and × has not closed it: what moved, Delete for the merged
## branches it took out of the stack (while they exist), Undo.
func _update_undo() -> void:
	var job: int = int(_last.get("job", -1))
	var moves: Array = _last.get("moves", [])
	_undo.visible = not _last.is_empty() and bool(_last.get("can_undo", false)) and not moves.is_empty() \
			and (_last.get("paused", {}) as Dictionary).is_empty() and not _closed.has(job)
	_undo_button.text = tr("Undo")
	_undo_close.tooltip_text = tr("Close")
	_delete.visible = false
	if not _undo.visible:
		return
	var stopped: bool = bool(_last.get("aborted", false)) or not (_last.get("blocked", []) as Array).is_empty()
	_undo_label.text = undo_text_of(moves.size(), String(_last["onto"]), stopped)
	var names: PackedStringArray = PackedStringArray()
	for m: Dictionary in moves:
		names.append(String(m["branch"]))
	_undo_label.tooltip_text = "\n".join(names)
	_deletable = PackedStringArray()
	var branches: PackedStringArray = PackedStringArray()
	for ref: Dictionary in session.branch_refs():
		if String(ref["kind"]) == "branch":
			branches.append(String(ref["short_name"]))
	for merged: String in _last.get("merged", PackedStringArray()) as PackedStringArray:
		if branches.has(merged):
			_deletable.append(merged)
	_delete.visible = not _deletable.is_empty()
	if _deletable.size() == 1:
		_delete.text = tr("Delete %s") % _deletable[0]
		_delete.tooltip_text = tr("Delete %s, merged, with its worktree if it has one") % _deletable[0]
	else:
		_delete.text = tr("Delete merged")
		_delete.tooltip_text = ", ".join(_deletable)
	_undo_button.tooltip_text = tr("Put every branch back where it was")


func _on_delete() -> void:
	if _deletable.size() == 1:
		delete_requested.emit(_deletable[0])
		return
	_delete_menu.clear()
	for branch: String in _deletable:
		_delete_menu.add_item(tr("Delete %s") % branch)
	var rect: Rect2 = _delete.get_global_rect()
	_delete_menu.popup(Rect2i(Vector2i(_delete.get_screen_position() + Vector2(0.0, rect.size.y)), Vector2i.ZERO))


func _build_chips() -> void:
	var content: HFlowContainer = _flow.content()
	for child: Node in content.get_children():
		content.remove_child(child)
		child.queue_free()
	if _stack.is_empty():
		return
	var base: StackChip = StackChip.new()
	base.set_base(String(_stack["base"]))
	base.menu_requested.connect(func(at: Vector2) -> void: branch_menu_requested.emit(base.branch_name(), at))
	content.add_child(base)
	for member: Dictionary in _stack["chain"]:
		var chip: StackChip = StackChip.new()
		chip.set_member(member)
		var name_of: String = String(member["branch"])
		chip.menu_requested.connect(func(at: Vector2) -> void: branch_menu_requested.emit(name_of, at))
		# The `›` wraps with the chip after it, never alone at a line's end.
		var link: HBoxContainer = HBoxContainer.new()
		link.add_theme_constant_override(&"separation", content.get_theme_constant(&"h_separation"))
		link.mouse_filter = Control.MOUSE_FILTER_IGNORE
		link.add_child(_separator())
		link.add_child(chip)
		content.add_child(link)
		var others: PackedStringArray = member["others"]
		if not others.is_empty():
			var fork: StackChip = StackChip.new()
			fork.set_fork(others)
			fork.menu_requested.connect(func(at: Vector2) -> void: fork_menu_requested.emit(others, at))
			content.add_child(fork)


func _separator() -> Label:
	var label: Label = Label.new()
	label.text = "›"
	label.theme_type_variation = &"StackSeparator"
	label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return label


## The strip names the nearest merged branch below the current one, unless
## × was pressed on that merge.
func _update_strip() -> void:
	_strip_member = {}
	var chain: Array = _stack.get("chain", [])
	# A merge the last Restack here took out of the stack is done with.
	var restacked: PackedStringArray = _last.get("merged", PackedStringArray())
	for member: Dictionary in chain:
		if bool(member["current"]):
			break
		if not String(member["merged"]).is_empty() and not restacked.has(String(member["branch"])):
			_strip_member = {"branch": String(member["branch"]), "tip": String(member["tip"])}
	if not _strip_member.is_empty() and _strip_kept():
		_strip_member = {}
	_strip.visible = not _strip_member.is_empty()
	if _strip.visible:
		_strip_label.text = tr("%s was merged") % String(_strip_member["branch"])
	_restack.text = tr("Restack")
	_close.tooltip_text = tr("Hide for this merge")


func _strip_key() -> String:
	return STRIP_STATE + str((String(_strip_member["branch"]) + " " + String(_strip_member["tip"])).hash())


func _state_folder() -> String:
	var main: String = session.main_worktree()
	return main if not main.is_empty() else session.repo_path()


func _strip_kept() -> bool:
	return int(Core.repo_ui_state(_state_folder()).get(_strip_key(), 0)) != 0


func _dismiss_strip() -> void:
	if _strip_member.is_empty():
		return
	Core.set_repo_ui_state(_state_folder(), _strip_key(), 1)
	refresh()


func _update_note() -> void:
	# The worktree where it waits has the operation banner instead.
	var elsewhere: bool = not _paused.is_empty() \
			and not Paths.same(String(_paused["worktree"]), session.toplevel())
	_note.visible = elsewhere
	if elsewhere:
		_note_label.text = tr("Restack paused at %s") % String(_paused["branch"])
	_show.text = tr("Show")


# --- For tests ---------------------------------------------------------------

func chips() -> Array[StackChip]:
	var out: Array[StackChip] = []
	for child: Node in _flow.content().get_children():
		if child is StackChip:
			out.append(child as StackChip)
		else:
			for inner: Node in child.get_children():
				if inner is StackChip:
					out.append(inner as StackChip)
	return out


## The chips' names in order, `›` left out.
func chip_names() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for chip: StackChip in chips():
		out.append(String(chip.texts()["name"]))
	return out


func bar_shown() -> bool:
	return visible and _bar.visible


func strip_text() -> String:
	return _strip_label.text if visible and _strip.visible else ""


func note_text() -> String:
	return _note_label.text if visible and _note.visible else ""


## The undo strip's text, "" while hidden.
func undo_text() -> String:
	return _undo_label.text if visible and _undo.visible else ""


func undo_button() -> Button:
	return _undo_button


func delete_button() -> Button:
	return _delete


func undo_close_button() -> Button:
	return _undo_close


func restack_button() -> Button:
	return _restack


func close_button() -> Button:
	return _close


func show_button() -> Button:
	return _show


func more_button() -> Button:
	return _more


func flow() -> ChipFlow:
	return _flow
