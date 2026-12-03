class_name FoldFileForm
extends Node
## Fold file… (docs/FOLDED_FILES.md): from a file's menu in Changes, a
## commit's files or Compare, adds a pattern for the file to a Folded files
## group. The form offers the patterns Ignore offers (this file, files with
## that name, its extension, its folder) and a custom one, the group (one of
## the chosen place's, or a new one) and where (this repository or every
## repository), with how many changed files the pattern folds.

## Saving the groups failed with `error`.
signal failed(error: String)

const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")
const WHERE: PackedStringArray = ["repo", "global"]

var _form: FormDialog = null
var _session: RepoSession = null
var _paths: PackedStringArray = PackedStringArray()
## The patterns offered (see `RepoSession.ignore_suggestions`).
var _suggestions: Array[Dictionary] = []
## `RepoSession.folded_settings()` when the form opened.
var _settings: Dictionary = {}
var _count_note: Label = null
## Fields are being set by code: their changes are not the user's.
var _setting: bool = false


func _ready() -> void:
	_form = FORM.instantiate() as FormDialog
	add_child(_form)
	_form.field_changed.connect(_on_field)


func form() -> FormDialog:
	return _form


## Opens the form for `paths` of `session`'s repository.
func open(session: RepoSession, paths: PackedStringArray) -> void:
	if session == null or paths.is_empty():
		return
	_session = session
	_paths = paths
	_settings = session.folded_settings()
	_suggestions.assign(session.ignore_suggestions(paths, ""))
	_setting = true
	_form.begin("Fold file" if paths.size() == 1 else "Fold files", "Fold", _submit)
	_form.set_ok_icon(AppTheme.icon(&"FileList"))
	var rules: PackedStringArray = PackedStringArray()
	for suggestion: Dictionary in _suggestions:
		rules.append(_rule_label(suggestion))
	rules.append(tr("Custom pattern"))
	_form.add_choice("rule", "Fold", rules)
	_form.add_line("pattern", "Pattern", String(_suggestions[0]["pattern"]) if not _suggestions.is_empty() else "")
	_count_note = _form.add_note("")
	_form.add_choice("where", "Where", PackedStringArray([tr("This repository"), tr("Every repository")]))
	(_form.field("where") as OptionButton).set_item_icon(0, AppTheme.icon(&"GitBranch"))
	(_form.field("where") as OptionButton).set_item_icon(1, AppTheme.icon(&"Tools"))
	_form.add_choice("group", "Group", PackedStringArray())
	_form.add_line("name", "Name", tr("Folded"))
	_form.validator = _validate
	_fill_groups()
	_setting = false
	_update()
	_form.open()


## What the form adds now: `{pattern, where, group, new}` (for tests).
func choice() -> Dictionary:
	var values: Dictionary = _form.values()
	var groups: Array[Dictionary] = _groups(_where())
	var index: int = (_form.field("group") as OptionButton).selected
	var is_new: bool = index < 0 or index >= groups.size()
	return {
		"pattern": String(values.get("pattern", "")).strip_edges(),
		"where": _where(),
		"group": String(values.get("name", "")).strip_edges() if is_new else String(groups[index]["name"]),
		"new": is_new,
	}


## The live count's text (for tests).
func count_text() -> String:
	return _count_note.text if _count_note != null else ""


func _where() -> String:
	var index: int = (_form.field("where") as OptionButton).selected
	return WHERE[clampi(index, 0, 1)]


func _groups(where: String) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	for group: Dictionary in _settings.get(where, []):
		out.append({"name": String(group["name"]), "patterns": PackedStringArray(group["patterns"]),
			"on": bool(group.get("on", true))})
	return out


## Fills the group choices of the chosen place, then "New group", which is
## chosen (an existing group is rarely about the same files).
func _fill_groups() -> void:
	var groups: OptionButton = _form.field("group") as OptionButton
	groups.clear()
	for group: Dictionary in _groups(_where()):
		groups.add_item(String(group["name"]))
	groups.add_item(tr("New group"))
	groups.selected = groups.item_count - 1


func _rule_label(suggestion: Dictionary) -> String:
	var subject: String = String(suggestion["subject"])
	var pattern: String = String(suggestion["pattern"])
	match String(suggestion["kind"]):
		"file":
			return tr("This file (%s)") % subject if _paths.size() == 1 else tr("These %d files") % _paths.size()
		"name":
			return tr("Files named %s, in any folder") % subject
		"extension":
			return tr("All %s files") % subject
		"extension_below":
			return tr("%s files in %s and below") % [subject, pattern.get_slice("/**", 0).trim_prefix("/") + "/"]
		"folder":
			return tr("The folder %s") % pattern.trim_prefix("/")
	return pattern


func _on_field(key: String) -> void:
	if _setting:
		return
	_setting = true
	match key:
		"rule":
			var index: int = (_form.field("rule") as OptionButton).selected
			if index < _suggestions.size():
				(_form.field("pattern") as LineEdit).text = String(_suggestions[index]["pattern"])
		"pattern":
			# An edited pattern is no longer one of the offered ones.
			var index: int = (_form.field("rule") as OptionButton).selected
			var text: String = (_form.field("pattern") as LineEdit).text.strip_edges()
			if index < _suggestions.size() and text != String(_suggestions[index]["pattern"]):
				(_form.field("rule") as OptionButton).selected = _suggestions.size()
		"where":
			_fill_groups()
	_setting = false
	_update()


func _update() -> void:
	var picked: Dictionary = choice()
	_form.set_field_visible("name", bool(picked["new"]))
	var pattern: String = String(picked["pattern"])
	var count: int = _session.folded_preview(PackedStringArray([pattern])) if not pattern.is_empty() else 0
	_count_note.text = tr("Folds %d changed files") % count if count != 1 else tr("Folds 1 changed file")
	_form.revalidate()


func _validate(_values: Dictionary) -> String:
	var picked: Dictionary = choice()
	if String(picked["pattern"]).is_empty():
		return tr("Type a pattern")
	if String(picked["group"]).is_empty():
		return tr("Name the group")
	if bool(picked["new"]):
		for group: Dictionary in _groups(String(picked["where"])):
			if String(group["name"]) == String(picked["group"]):
				return tr("A group has that name")
	return ""


func _submit(_values: Dictionary) -> void:
	var picked: Dictionary = choice()
	var where: String = String(picked["where"])
	var groups: Array[Dictionary] = _groups(where)
	var pattern: String = String(picked["pattern"])
	var found: bool = false
	for group: Dictionary in groups:
		if String(group["name"]) == String(picked["group"]):
			var patterns: PackedStringArray = PackedStringArray(group["patterns"])
			if not patterns.has(pattern):
				patterns.append(pattern)
			group["patterns"] = patterns
			group["on"] = true
			found = true
	if not found:
		groups.append({"name": String(picked["group"]), "patterns": PackedStringArray([pattern]), "on": true})
	var error: String = ""
	if where == "repo":
		error = _session.set_repo_folded(groups, PackedStringArray(_settings.get("global_off", PackedStringArray())))
	else:
		var off: PackedStringArray = PackedStringArray(_settings.get("global_off", PackedStringArray()))
		error = _session.set_global_folded(groups)
		# Folding it from here means it folds here.
		if error.is_empty() and off.has(String(picked["group"])):
			off.erase(String(picked["group"]))
			error = _session.set_repo_folded(_groups("repo"), off)
	if not error.is_empty():
		failed.emit(error)
