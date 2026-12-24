class_name CommitProfilesDialog
extends AcceptDialog
## Commit profiles… (UX.md Commit identity): the identities you commit as,
## saved with a label, a signing key and folders. The left column lists the
## profiles (avatar, label, email and badges: Global, folders, signing, the
## Home repositories linked to it), then the identities in use that no
## profile has, each with an In use badge; the right side is the picked
## entry's form (`ProfileForm`). An identity in use becomes a profile with
## Save as profile, which links nothing. The first profile saved while
## nobody has a global identity becomes it. Nothing is written before Save; picking another entry or closing
## with unsaved edits asks Save / Discard. A profile's ⋯ holds Use as global
## and Remove, each confirmed first; they, and Use <label> on the overrides
## line, end with an Undo toast (`ProfileUndoToasts`, owned by the main
## window). Up and Down move through the column; Enter or a click picks.
##
## How git applies profiles has limits the texts mention: a worktree follows
## the folder rules by its main repository's folder, a `[user]` added to the
## global config later wins over folder rules, and Remove only unsets Home's
## repositories.

## A change with an Undo toast started: `ProfileUndoToasts.track`.
signal undoable(job: int, text: String)

const THEME_TYPE: StringName = &"CommitProfilesDialog"
const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")
const PROFILES_JOB: String = "write commit profiles"

## The repository the window was opened from (avatars, the profile in effect).
var _session: RepoSession = null
var _rows_box: VBoxContainer = VBoxContainer.new()
var _scroll: ScrollContainer = ScrollContainer.new()
var _add: Button = Button.new()
var _title: Label = Label.new()
var _form: ProfileForm = ProfileForm.new()
var _rows: Array[ProfileRow] = []
## The entry the form shows (`ProfileRow.key`), "new" for a blank profile.
var _selected: String = ""
## `Core.profiles_overview()` as last read.
var _overview: Dictionary = {}
## The question before unsaved edits are left: Save / Discard / Cancel.
var _leave: FormDialog = FORM.instantiate() as FormDialog
var _leave_then: Callable = Callable()
var _confirm: FormDialog = null
## The save job running and what follows it (`func(id: String)`).
## Saves still writing their git files: job id → `{id, then}`, where
## `then` (may be invalid) runs with the profile id once the job is done.
var _saves: Dictionary[int, Dictionary] = {}
## The Use as global job of a first profile saved, while it runs (else -1).
var _global_job: int = -1
## Closing waits for the Save / Discard answer.
var _closing: bool = false


func _ready() -> void:
	ok_button_text = tr("Close")
	min_size = Vector2i(get_theme_constant(&"min_width", THEME_TYPE), get_theme_constant(&"min_height", THEME_TYPE))
	var root: HBoxContainer = HBoxContainer.new()
	root.add_theme_constant_override(&"separation", get_theme_constant(&"column_separation", THEME_TYPE))
	add_child(root)
	var column: VBoxContainer = VBoxContainer.new()
	column.name = "Column"
	column.custom_minimum_size.x = float(get_theme_constant(&"list_width", THEME_TYPE))
	root.add_child(column)
	var header: HBoxContainer = HBoxContainer.new()
	column.add_child(header)
	_title.theme_type_variation = &"FoldedFilesSection"
	_title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_title.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	header.add_child(_title)
	_add.name = "NewProfile"
	_add.icon = AppTheme.icon(&"Add")
	_add.flat = true
	_add.pressed.connect(func() -> void: request_select("new"))
	header.add_child(_add)
	_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	column.add_child(_scroll)
	_rows_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_rows_box.add_theme_constant_override(&"separation", 1)
	_scroll.add_child(_rows_box)
	root.add_child(VSeparator.new())
	_form.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_form.save_pressed.connect(save)
	_form.revert_pressed.connect(func() -> void: _form.revert())
	_form.menu_chosen.connect(func(id: String) -> void:
		if id == "global":
			confirm_global()
		else:
			confirm_remove())
	_form.overrides_pressed.connect(use_here)
	root.add_child(_form)
	_leave.canceled.connect(func() -> void: _answer("cancel"))
	add_child(_leave)
	dialog_hide_on_ok = false
	confirmed.connect(_on_close)
	# × and Escape hide the dialog before anyone can ask: show it again.
	canceled.connect(func() -> void:
		if _form.has_unsaved() and not _closing:
			show()
			_on_close())
	Core.identities_loaded.connect(func() -> void:
		if visible:
			refresh())
	Core.signing_keys_loaded.connect(func() -> void: _form.set_keys(Core.signing_keys()))
	Core.repository_job_finished.connect(_on_job_finished)
	_translate()


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_translate()
		if visible:
			refresh()


func _translate() -> void:
	title = tr("Commit profiles")
	ok_button_text = tr("Close")
	_title.text = tr("Profiles")
	_add.tooltip_text = tr("New profile")


## Opens on the profile in effect in `session`'s repository, else the
## first entry (or a new one when there is none); `session` also shows
## profile pictures.
func open(session: RepoSession = null) -> void:
	_open(session)
	var here: String = String(session.commit_profile().get("id", "")) if session != null else ""
	if not here.is_empty() and row("profile:" + here) != null:
		_select("profile:" + here)
	else:
		_select_first()


func _open(session: RepoSession) -> void:
	_session = session
	_closing = false
	Core.load_identities()
	Core.load_signing_keys()
	_form.set_keys(Core.signing_keys())
	_overview = Core.profiles_overview()
	_build_rows()
	if not visible:
		popup_centered(Vector2i(get_theme_constant(&"width", THEME_TYPE), get_theme_constant(&"height", THEME_TYPE)))


## Reads the list again; the form keeps unsaved edits, else shows the entry
## as saved.
func refresh() -> void:
	_overview = Core.profiles_overview()
	_build_rows()
	var data: Dictionary = _entry(_selected)
	if _selected == "new":
		return
	if data.is_empty():
		_select_first()
		return
	if _form.has_unsaved():
		_form.set_global(bool(data.get("global", false)))
	else:
		_form.show_entry(data, _kind(_selected))
	_update_overrides()


func form() -> ProfileForm:
	return _form


func rows() -> Array[ProfileRow]:
	return _rows


func row(key: String) -> ProfileRow:
	for item: ProfileRow in _rows:
		if item.key == key:
			return item
	return null


func selected_key() -> String:
	return _selected


## The column's rows (for tests): `Work <sam@work.example> [Global, 1 folder]`,
## `* ` before the selected one, the badges (`In use` among them) after.
func lines() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for child: Node in _rows_box.get_children():
		if child is ProfileRow:
			var item: ProfileRow = child as ProfileRow
			var badges: PackedStringArray = item.badge_texts()
			out.append("%s%s <%s>%s" % ["* " if item.is_selected() else "", item.title_text(),
					item.entry.get("email", ""), " [%s]" % ", ".join(badges) if not badges.is_empty() else ""])
	return out


## The open confirmation (Use as global, Remove), or null.
func confirmation() -> FormDialog:
	return _confirm if _confirm != null and _confirm.visible else null


## The Save / Discard question while it shows, or null.
func leave_question() -> FormDialog:
	return _leave if _leave.visible else null


## Answers the Save / Discard question: `save`, `discard` or `cancel`.
func answer(choice: String) -> void:
	if not _leave.visible:
		return
	_leave.hide()
	_answer(choice)


## Picks `key` (a row's key or "new"), asking first when the form has
## unsaved edits.
func request_select(key: String) -> void:
	if key == _selected and key != "new":
		return
	_leave_or(func() -> void: _select(key))


## Save: writes the form's profile. An identity in use becomes a new
## profile; a new one becomes the global identity when nobody has one.
func save() -> void:
	if not _form.block_reason().is_empty():
		return
	var values: Dictionary = _form.values()
	# Read now: a first profile made global since the list was built counts.
	var first: bool = _form.mode != "profile" and not _has_global(Core.profiles_overview()) \
			and _global_job < 0 and not _saves.values().any(func(pending: Dictionary) -> bool:
				return (pending["then"] as Callable).is_valid())
	var result: Dictionary = Core.save_profile(values)
	var kind: String = String(result.get("error", ""))
	if not kind.is_empty():
		_form.set_error(error_text(result))
		return
	_form.set_error("")
	var id: String = String(result["id"])
	var then: Callable = Callable()
	if first:
		then = _make_global
	_saves[int(result["job"])] = {"id": id, "then": then}
	_overview = Core.profiles_overview()
	_build_rows()
	_select("profile:" + id)


## A save's error as the form shows it (`Core.save_profile`'s result).
static func error_text(result: Dictionary) -> String:
	var arg: String = String(result.get("error_arg", ""))
	match String(result.get("error", "")):
		"label_missing":
			return TranslationServer.translate("Enter a label")
		"name_missing":
			return TranslationServer.translate("Enter a name")
		"email_missing":
			return TranslationServer.translate("Enter an email address")
		"key_missing":
			return TranslationServer.translate("Choose a key")
		"label_taken":
			return TranslationServer.translate("Another profile is called %s") % arg
		"folder_taken":
			return TranslationServer.translate("%s already belongs to %s") % [arg, String(result.get("error_owner", ""))]
		"not_found":
			return TranslationServer.translate("This profile was removed")
		"no_folder":
			return TranslationServer.translate("Profiles need a config file")
	return TranslationServer.translate("Cannot save the profile: %s") % arg


## Use as global on the selected profile, after its confirmation: what the
## global config loses.
func confirm_global() -> void:
	var data: Dictionary = _entry(_selected)
	if data.is_empty() or bool(data.get("global", false)):
		return
	var label: String = String(data["label"])
	var ask: FormDialog = _new_confirm(tr("Use %s as global?") % label, tr("Use as global"),
			func(_values: Dictionary) -> void: use_as_global())
	ask.add_note(tr("Repositories without a folder rule or their own identity commit as %s.") % label)
	ask.add_plain_item(&"Globe", label, [{"text": String(data["email"]), "tone": &""}])
	for known: Dictionary in _in_use_global():
		ask.add_plain_item(&"Remove", "%s <%s>" % [known["name"], known["email"]],
				[{"text": tr("Removed from the global config"), "tone": &"warning"}])
	ask.open()


## Use as global, without asking (the confirmation's OK).
func use_as_global() -> void:
	var data: Dictionary = _entry(_selected)
	if data.is_empty():
		return
	var job: int = Core.use_profile_as_global(String(data["id"]))
	undoable.emit(job, tr("%s is the global identity") % String(data["label"]))
	refresh()


## Remove on the selected profile, after its confirmation naming what is set
## to it: Global, its folders, the Home repositories linked.
func confirm_remove() -> void:
	var data: Dictionary = _entry(_selected)
	if data.is_empty():
		return
	var label: String = String(data["label"])
	var ask: FormDialog = _new_confirm(tr("Remove %s?") % label, tr("Remove"),
			func(_values: Dictionary) -> void: remove())
	ask.add_plain_item(&"User", label, [{"text": String(data["email"]), "tone": &""}])
	var items: Array = []
	if bool(data.get("global", false)):
		items.append({"icon": &"Globe", "text": tr("Global identity"), "facts": [], "plain": true})
	for folder: String in PackedStringArray(data.get("folders", PackedStringArray())):
		items.append({"icon": &"Folder", "text": _form.short_path(folder, 2.0 * float(get_theme_constant(&"chip_max_width", THEME_TYPE))),
				"facts": [], "tooltip": folder, "plain": true})
	for repo: String in PackedStringArray(data.get("linked", PackedStringArray())):
		items.append({"icon": &"Link", "text": repo.get_file(), "facts": [], "tooltip": repo, "plain": true})
	if not items.is_empty():
		ask.add_note(tr("These commit as the global identity again:"))
		ask.add_items(items, 6)
	ask.make_destructive()
	ask.open()


## Removes the selected profile, without asking (the confirmation's OK).
func remove() -> void:
	var data: Dictionary = _entry(_selected)
	if data.is_empty():
		return
	var job: int = Core.remove_profile(String(data["id"]))
	undoable.emit(job, tr("Removed %s") % String(data["label"]))
	_overview = Core.profiles_overview()
	_build_rows()
	_select_first()


## Use <label> on the overrides line: the repositories under the profile's
## folders drop their own identity.
func use_here() -> void:
	var data: Dictionary = _entry(_selected)
	if data.is_empty():
		return
	var job: int = Core.clear_folder_overrides(String(data["id"]))
	undoable.emit(job, tr("Repositories under its folders commit as %s") % String(data["label"]))


func _new_confirm(title_text: String, ok_text: String, on_submit: Callable) -> FormDialog:
	if _confirm == null:
		_confirm = FORM.instantiate() as FormDialog
		add_child(_confirm)
	_confirm.begin(title_text, ok_text, on_submit)
	return _confirm


## Whether the global config has an identity of its own (in use).
func _in_use_global() -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	for value: Variant in _overview.get("in_use", []) as Array:
		var known: Dictionary = value as Dictionary
		if bool(known.get("global", false)):
			out.append(known)
	return out


## Whether some profile, or the global config itself, gives every
## repository an identity.
func _has_global(overview: Dictionary) -> bool:
	for value: Variant in overview.get("in_use", []) as Array:
		if bool((value as Dictionary).get("global", false)):
			return true
	for value: Variant in overview.get("profiles", []) as Array:
		if bool((value as Dictionary).get("global", false)):
			return true
	return false


## The first profile saved while nobody has a global identity becomes it,
## with an Undo toast.
func _make_global(id: String) -> void:
	var data: Dictionary = _entry("profile:" + id)
	var job: int = Core.use_profile_as_global(id)
	if job >= 0:
		_global_job = job
		undoable.emit(job, tr("%s is the global identity") % String(data.get("label", "")))


func _build_rows() -> void:
	for child: Node in _rows_box.get_children():
		_rows_box.remove_child(child)
		child.queue_free()
	_rows.clear()
	for value: Variant in _overview.get("profiles", []) as Array:
		_add_row(value as Dictionary, true)
	for value: Variant in _overview.get("in_use", []) as Array:
		_add_row(value as Dictionary, false)
	for item: ProfileRow in _rows:
		item.set_selected(item.key == _selected)
	_chain_rows()


## Up/Down step through the rows, not by
## geometry into the form beside them.
func _chain_rows() -> void:
	for i: int in _rows.size():
		var item: ProfileRow = _rows[i]
		var above: Control = _rows[i - 1] if i > 0 else _add
		var below: Control = _rows[i + 1] if i + 1 < _rows.size() else item
		item.focus_neighbor_top = item.get_path_to(above)
		item.focus_neighbor_bottom = item.get_path_to(below)


func _add_row(data: Dictionary, is_profile: bool) -> void:
	var item: ProfileRow = ProfileRow.new()
	item.setup(data, is_profile)
	item.set_session(_session)
	item.pressed.connect(func() -> void: request_select(item.key))
	_rows_box.add_child(item)
	_rows.append(item)


func _select_first() -> void:
	_select(_rows[0].key if not _rows.is_empty() else "new")


## Shows `key`'s entry in the form.
func _select(key: String) -> void:
	_selected = key
	for item: ProfileRow in _rows:
		item.set_selected(item.key == key)
	var target: ProfileRow = row(key)
	if target != null:
		_scroll.ensure_control_visible(target)
		_focus_later.call_deferred(target)
	_form.show_entry(_entry(key), _kind(key))
	if key == "new":
		_focus_later.call_deferred(_form.field("name"))
	_update_overrides()


## Focus after the frame's rebuilds: a row may be gone by then.
func _focus_later(control: Control) -> void:
	if is_instance_valid(control) and control.is_visible_in_tree():
		control.grab_focus()


func _update_overrides() -> void:
	var data: Dictionary = _entry(_selected)
	if _kind(_selected) != "profile" or data.is_empty():
		_form.set_overrides([], "")
		return
	var list: Array[Dictionary] = []
	for value: Variant in Core.folder_overrides(String(data["id"])):
		list.append(value as Dictionary)
	_form.set_overrides(list, String(data["label"]))


func _entry(key: String) -> Dictionary:
	for item: ProfileRow in _rows:
		if item.key == key:
			return item.entry
	return {}


static func _kind(key: String) -> String:
	if key.begins_with("profile:"):
		return "profile"
	return "use" if key.begins_with("use:") else "new"


## Runs `then` now, or after the Save / Discard question when the form has
## unsaved edits (Save runs it once saved).
func _leave_or(then: Callable) -> void:
	if not _form.has_unsaved():
		then.call()
		return
	if _leave.visible:
		return
	_leave_then = then
	# As the other unsaved-edits questions: what it is about, then Discard
	# apart at the left, Cancel and Save on the right.
	_leave.begin("Unsaved changes", "Save", func(_values: Dictionary) -> void: _answer("save"))
	_leave.narrow()
	_leave.set_ok_icon(AppTheme.icon(&"Save"))
	_leave.add_subject(&"User", _entry_name(), [{"text": tr("Unsaved")}])
	_leave.set_alternative("Discard", func() -> void: _answer("discard"), true)
	_leave.open()


func _entry_name() -> String:
	var label: String = String(_form.values()["label"])
	return label if not label.is_empty() else tr("New profile")


func _answer(choice: String) -> void:
	var then: Callable = _leave_then
	_leave_then = Callable()
	match choice:
		"save":
			if not _form.block_reason().is_empty():
				_form.set_error(_form.block_reason())
				_closing = false
				return
			save()
			if then.is_valid():
				then.call()
		"discard":
			_form.revert()
			_form.show_entry(_entry(_selected), _kind(_selected))
			if then.is_valid():
				then.call()
		_:
			_closing = false


## Close (or ×) with unsaved edits asks first.
func _on_close() -> void:
	if _closing:
		return
	if not _form.has_unsaved():
		hide()
		return
	_closing = true
	_leave_or(func() -> void:
		_closing = false
		hide())


func _on_job_finished(job: int, _path: String, label: String, ok: bool, error: Dictionary) -> void:
	if job == _global_job:
		_global_job = -1
	if label != PROFILES_JOB or not _saves.has(job):
		return
	var pending: Dictionary = _saves[job]
	_saves.erase(job)
	var then: Callable = pending["then"]
	if not ok:
		_form.set_error(tr("Cannot save the profile: %s") % String(error.get("stderr", error.get("title", ""))))
		return
	if then.is_valid():
		then.call(String(pending["id"]))
