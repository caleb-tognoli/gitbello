class_name VersionButton
extends Button
## Which version of the files a view reads, at the left end of its filter
## field (`FilterField.set_lead_button`) in place of the search icon: an icon for
## the working copy, a branch, a remote branch, a tag or a commit, in the
## accent off the working copy, its name in the tooltip. A click (Alt+Up in
## the field, `view.version`) opens the shared picker (`ComparePicker`), as
## the preview's `VersionChip` does. A version is its spec ("" for the
## working copy, a branch's or tag's full name, a commit's hash, a shelf) and
## its name (a ref's short name, a commit's subject). The button only asks
## (`version_chosen`): the view shows the version it reads with
## `show_version`.

## Another version was picked.
signal version_chosen(spec: String, version_name: String)

const HEADS: String = "refs/heads/"
const REMOTES: String = "refs/remotes/"
const TAGS: String = "refs/tags/"
## A shelf, by its hash: Files opens one from Shelves (the picker lists none).
const SHELF: String = "shelf:"

var session: RepoSession = null:
	set(value):
		session = value
		_picker.session = value

var _spec: String = ""
var _name: String = ""
var _picker: ComparePicker = ComparePicker.new()


func _init() -> void:
	theme_type_variation = &"FilterFieldOptions"
	focus_mode = Control.FOCUS_NONE
	size_flags_vertical = Control.SIZE_FILL
	toggle_mode = true
	_picker.full_names = true
	_picker.side_chosen.connect(_on_chosen)
	add_child(_picker)
	pressed.connect(func() -> void:
		_update()
		open_picker())


func _ready() -> void:
	_update()


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_update()


## Shows the version read, `spec` named `version_name`.
func show_version(spec: String, version_name: String) -> void:
	_spec = spec
	_name = version_name
	_update()


## The version shown ("" for the working copy).
func shown_spec() -> String:
	return _spec


## Opens the picker under `anchor` (the button itself without one), on the
## version shown.
func open_picker(anchor: Control = null) -> void:
	_picker.open_below(anchor if anchor != null else self, true, _spec, _name)


func picker() -> ComparePicker:
	return _picker


## The icon of the version `version_spec`.
static func icon_name(version_spec: String) -> StringName:
	if version_spec.is_empty():
		return &"FileList"
	if version_spec.begins_with(HEADS):
		return &"GitBranch"
	if version_spec.begins_with(REMOTES):
		return &"GitRemote"
	if version_spec.begins_with(TAGS):
		return &"GitTag"
	if version_spec.begins_with(SHELF):
		return &"GitShelf"
	return &"GitCommit"


## What `version_spec` is called: `version_name`, else the short name or
## hash it holds.
static func label_of(version_spec: String, version_name: String) -> String:
	if version_spec.is_empty():
		return TranslationServer.translate("Working copy")
	if not version_name.is_empty():
		return version_name
	for prefix: String in [HEADS, REMOTES, TAGS]:
		if version_spec.begins_with(prefix):
			return version_spec.trim_prefix(prefix)
	if version_spec.begins_with(SHELF):
		return TranslationServer.translate("Shelf")
	return ShortHash.of(version_spec)


## Where a file's history reads from for `version_spec`: a branch or tag by
## its short name (as File history's own picker gives it) unless a branch and
## a tag share it; "" for the working copy and a shelf.
static func history_start(in_session: RepoSession, version_spec: String) -> String:
	if version_spec.begins_with(SHELF):
		return ""
	if in_session == null or not version_spec.begins_with("refs/"):
		return version_spec
	var short: String = label_of(version_spec, "")
	var same: int = 0
	for ref: Dictionary in in_session.branch_refs():
		same += int(String(ref["short_name"]) == short)
	for tag: Dictionary in in_session.tags():
		same += int(String(tag["name"]) == short)
	return short if same == 1 else version_spec


## The tooltip of a control showing `version_spec`: its name, the commit it
## is at and the picker's shortcut.
static func tooltip_of(version_spec: String, version_name: String, in_session: RepoSession) -> String:
	var commit: String = version_spec if not version_spec.begins_with(SHELF) else ""
	if version_spec.begins_with(TAGS):
		commit = ""
		for tag: Dictionary in in_session.tags() if in_session != null else []:
			if TAGS + String(tag["name"]) == version_spec:
				commit = String(tag["commit"])
	elif version_spec.begins_with("refs/"):
		commit = ""
		for ref: Dictionary in in_session.branch_refs() if in_session != null else []:
			if String(ref["name"]) == version_spec:
				commit = String(ref["commit"])
	return TooltipCard.text_for(label_of(version_spec, version_name), Actions.shortcut_text(&"view.version"),
			PackedStringArray([ShortHash.of(commit)]))


func _get_tooltip(_at_position: Vector2) -> String:
	return tooltip_of(_spec, _name, session)


func _update() -> void:
	icon = AppTheme.icon(icon_name(_spec))
	set_pressed_no_signal(not _spec.is_empty())
	# `_get_tooltip` says it when asked: a branch moves without a new version.
	tooltip_text = label_of(_spec, _name)


func _on_chosen(chosen: String, _working: bool) -> void:
	if chosen != _spec:
		version_chosen.emit(chosen, _picker.chosen_name() if not chosen.is_empty() else "")
