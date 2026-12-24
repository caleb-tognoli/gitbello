class_name LibraryOps
extends Node
## The Home flows (UX.md Home): Clone, Add existing folder, Scan,
## Create and Initialize folder, and the actions on a library entry. Clones
## run in the background and show as cards on Home (`clones()`); Create and
## Initialize keep their form open with progress and errors.

## The shell should open `path` (a repository, or a folder inside one).
signal open_requested(path: String)
## A clone started, progressed, failed or ended (Home updates its cards).
signal clones_changed()
## A clone finished; `path` is in the library now.
signal clone_finished(path: String)

const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")
## The `.gitignore` button's text without a template.
const NO_TEMPLATE: String = "None"
## Label of the job that writes a new clone's commit-graph (silent unless it fails).
const COMMIT_GRAPH_LABEL: String = "write commit-graph"

## Where toasts go (set by the shell).
var toasts: Toasts = null
## `func(path: String) -> bool`: whether a tab shows repository `path`.
var is_open: Callable = Callable()
## `func(path: String) -> void`: closes the tab of repository `path`.
var close_repo: Callable = Callable()

var _form: FormDialog = FORM.instantiate() as FormDialog
## Create's and Initialize folder's `.gitignore` template ("" for none), its
## button and the popover that picks it.
var _template: String = ""
var _template_button: Button = null
var _template_popover: GitignoreTemplatePopover = GitignoreTemplatePopover.new()
## The form initializes a folder that has files (else it creates one).
var _existing: bool = false
## The yes/no questions (see `_question`).
var _confirm: FormDialog = FORM.instantiate() as FormDialog
var _scan: ScanDialog = ScanDialog.new()
## Open on SSH host… (docs/SSH.md).
var _ssh: SshOpenForm = SshOpenForm.new()
## Clone jobs: job id -> `{job, url, path, name, options, percent, text,
## error (what failed, in a line, or ""), kind (the error's), details (all
## git said)}`.
var _clones: Dictionary[int, Dictionary] = {}
## The failed clone the Clone form is changing (Edit…), or -1.
var _edited_clone: int = -1
## Clean up repositories…: its form (its own, so that no other form takes its
## place while it checks) and the entries it lists (`Core.missing_repos`).
var _cleanup: FormDialog = FORM.instantiate() as FormDialog
var _cleanup_list: Array[Dictionary] = []
## The Create or Initialize job the form shows, or -1.
var _form_job: int = -1
## The form's job status and progress (made by `_add_status`).
var _status: Label = null
var _progress: ProgressBar = null
## Location checks: job id -> `func(result: Dictionary) -> void`.
var _checks: Dictionary[int, Callable] = {}
## Running Trust jobs (`trust`).
var _trusts: Dictionary[int, bool] = {}
## Clone's Destination: a folder here or on an SSH host.
var _clone_to: LocationField = null
## The folder a clone goes in while its destination follows the URL.
var _clone_parent: String = ""
## Whether Forward my ssh agent was changed by hand (else it follows the host).
var _forward_touched: bool = false
## The Initial branch the open Create or Initialize form was given, while a
## fresh read of git's `init.defaultBranch` may still replace it; "" otherwise.
var _branch_prefill: String = ""
## That read's job, or -1.
var _default_branch_job: int = -1


func _ready() -> void:
	add_child(_form)
	add_child(_confirm)
	add_child(_cleanup)
	add_child(_scan)
	add_child(_ssh)
	_ssh.open_requested.connect(func(path: String) -> void: open_requested.emit(path))
	_form.add_child(_template_popover)
	_template_popover.chosen.connect(_on_template_chosen)
	_form.field_changed.connect(_on_field_changed)
	_form.canceled.connect(_on_form_canceled)
	Core.repository_job_progress.connect(_on_job_progress)
	Core.repository_job_finished.connect(_on_job_finished)
	Core.repository_job_cancelled.connect(_on_job_cancelled)
	Core.missing_repos_ready.connect(_on_missing_repos)
	_default_branch_job = Core.load_default_branch()


func form() -> FormDialog:
	return _form


## The last question asked (for tests), or null.
func confirm_dialog() -> FormDialog:
	return _confirm


func scan_dialog() -> ScanDialog:
	return _scan


func ssh_form() -> SshOpenForm:
	return _ssh


## Opens Open on SSH host…, with `host` and `path` filled in when given.
func open_ssh(host: String = "", path: String = "") -> void:
	_ssh.open(host, path)


# --- Clone ------------------------------------------------------------------

## Opens the Clone form, with `url` or a git URL from the clipboard. It
## starts on this computer unless `destination` is on an SSH host. `options`
## fills in the rest (`{branch, submodules}`).
func clone(url: String = "", destination: String = "", options: Dictionary = {}) -> void:
	_edited_clone = -1
	if url.is_empty():
		var clipboard: String = DisplayServer.clipboard_get().strip_edges()
		if looks_like_git_url(clipboard):
			url = clipboard
	_branch_prefill = ""
	_forward_touched = false
	_clone_parent = default_clone_folder()
	_form.begin("Clone repository", "Clone", _start_clone)
	_form.hide_on_submit = true
	_form.add_line("url", "Repository URL", url, false, "https://github.com/user/repository.git")
	_clone_to = LocationField.new()
	_form.add_control("host", tr("Host"), _clone_to.host_line, true)
	_form.add_control("destination", tr("Destination"), _clone_to, true)
	_form.add_control("check", "", _clone_to.check_row)
	_form.add_check("forward", "Forward my ssh agent").toggled.connect(func(_on: bool) -> void: _forward_touched = true)
	_clone_to.host_picked.connect(_on_clone_host)
	_clone_to.submitted.connect(func() -> void: _form.submit())
	_clone_to.changed.connect(_form.revalidate)
	_clone_to.layout_changed.connect(_show_clone_fields)
	_form.add_line("branch", "Branch", String(options.get("branch", "")), true, "The remote's default branch")
	_form.add_check("submodules", "Clone submodules too", bool(options.get("submodules", false)))
	_form.validator = _validate_clone
	_form.set_ok_icon(Actions.icon(&"repo.clone"))
	_form.wide()
	_clone_to.partial = clone_name(url).is_empty()
	var known: bool = not destination.is_empty()
	_clone_to.begin(destination if known else _clone_parent.path_join(clone_name(url)), known)
	_form.open()


## Clone's Destination field (tests and visual scripts).
func clone_destination() -> LocationField:
	return _clone_to


## Another computer: the clone goes where the last one on it went.
func _on_clone_host() -> void:
	_clone_parent = Core.host_clone_folder(_clone_to.host()) if _clone_to.is_remote() else default_clone_folder()
	_follow_clone_url()


## Names the destination after the URL, unless the user wrote it.
func _follow_clone_url() -> void:
	var clone_folder: String = clone_name(String(_form.values()["url"]))
	_clone_to.partial = clone_folder.is_empty() and not _clone_to.is_edited()
	if not _clone_to.is_edited():
		_clone_to.set_folder(_clone_parent.path_join(clone_folder))


## Shows Clone's rows for a host: its name (Other host…), what the check
## found, and Forward my ssh agent as the host has it.
func _show_clone_fields() -> void:
	_form.set_field_visible("host", _clone_to.shows_host_line())
	_form.set_field_visible("check", _clone_to.shows_check())
	_form.set_field_visible("forward", _clone_to.is_remote())
	if not _forward_touched:
		var host: String = _clone_to.host()
		(_form.field("forward") as CheckBox).set_pressed_no_signal(not host.is_empty() and Core.forward_agent(host))
	if _form.visible:
		_form.fit()
		_clone_to.fit_list()


## Running and failed clones, oldest first.
func clones() -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	for job: int in _clones:
		out.append(_clones[job])
	return out


func cancel_clone(job: int) -> void:
	Core.cancel_repository_job(job)


## Forgets a failed clone.
func dismiss_clone(job: int) -> void:
	if _clones.erase(job):
		clones_changed.emit()


## Opens a terminal at the login's home on the host a clone failed on (its
## folder may not be there), to sign in to the remote or look around.
func open_clone_terminal(job: int) -> void:
	var on_host: Dictionary = Core.ssh_location(String((_clones.get(job, {}) as Dictionary).get("path", "")))
	if not on_host.is_empty():
		open_terminal(Core.ssh_url(String(on_host["host"]), "~"))


## Runs a failed clone again as it was started, in its place.
func retry_clone(job: int) -> void:
	var entry: Dictionary = _clones.get(job, {})
	if not entry.is_empty():
		_run_clone(String(entry["url"]), String(entry["path"]), entry["options"], job)


## Opens the form with a failed clone's values. Its card stays until the
## changed clone starts in its place.
func edit_clone(job: int) -> void:
	var entry: Dictionary = _clones.get(job, {})
	if not entry.is_empty():
		clone(String(entry["url"]), String(entry["path"]), entry["options"])
		_edited_clone = job


## The Settings folder for clones, the last one used, or the documents folder.
static func default_clone_folder() -> String:
	var folder: String = Core.clone_folder()
	return folder if not folder.is_empty() else OS.get_system_dir(OS.SYSTEM_DIR_DOCUMENTS)


## Whether `text` (one line) looks like something `git clone` takes.
static func looks_like_git_url(text: String) -> bool:
	if text.is_empty() or text.contains("\n") or text.contains(" "):
		return false
	for prefix: String in ["https://", "http://", "ssh://", "git://", "git@"]:
		if text.begins_with(prefix):
			return true
	return text.ends_with(".git")


## The folder name a clone of `url` gets (`repository` of `…/repository.git`).
static func clone_name(url: String) -> String:
	var source: String = url.strip_edges().replace("\\", "/")
	while source.ends_with("/"):
		source = source.left(-1)
	var repo_name: String = source.get_file()
	if repo_name == ".git":
		repo_name = source.get_base_dir().get_file()
	if repo_name.contains(":"):
		repo_name = repo_name.get_slice(":", repo_name.get_slice_count(":") - 1)
	return repo_name.trim_suffix(".git")


func _validate_clone(fields: Dictionary) -> String:
	if String(fields["url"]).strip_edges().is_empty():
		return "Enter a repository URL or path."
	var branch: String = String(fields["branch"]).strip_edges()
	if not branch.is_empty():
		var error: String = Core.ref_name_error(branch)
		if not error.is_empty():
			return error
	# A host's folder was checked there.
	return _clone_to.host_error() if _clone_to.is_remote() else Core.new_repository_path_error(_clone_to.folder())


func _start_clone(fields: Dictionary) -> void:
	var url: String = String(fields["url"]).strip_edges()
	var path: String = _clone_to.location()
	var host: String = _clone_to.host()
	if not host.is_empty() and bool(fields["forward"]) != Core.forward_agent(host):
		Core.set_forward_agent(host, bool(fields["forward"]))
	_run_clone(url, path, {"branch": String(fields["branch"]), "submodules": bool(fields["submodules"])},
			_edited_clone)


## Starts a clone, in the place of the failed clone `instead` (-1: after the
## others).
func _run_clone(url: String, path: String, options: Dictionary, instead: int) -> void:
	var job: int = Core.clone_repository(url, path, options)
	if job < 0:
		_toast_error("Cannot clone", L10n.runtime_error(Core.start_error()))
		return
	var entry: Dictionary = {"job": job, "url": url, "path": path, "name": path.replace("\\", "/").get_file(),
		"options": options, "percent": -1, "text": "", "error": "", "kind": "", "details": ""}
	var kept: Dictionary[int, Dictionary] = {}
	for other: int in _clones:
		if other == instead:
			kept[job] = entry
		else:
			kept[other] = _clones[other]
	kept[job] = entry
	_clones = kept
	clones_changed.emit()


## What a failed clone's card says: what is wrong with the remote when git's
## words show it, else git's line.
static func clone_error(error: Dictionary) -> String:
	if String(error.get("kind", "")) == "remote_not_found":
		return TranslationServer.translate("Check the URL or access")
	var remote: String = L10n.remote_error(error)
	if not remote.is_empty():
		return remote
	var message: String = String(error.get("message", ""))
	return message if not message.is_empty() else String(TranslationServer.translate("The git operation failed."))


# --- Create and Initialize folder -------------------------------------------

func create() -> void:
	_existing = false
	_form.begin("Create repository", "Create repository", _start_create.bind(false))
	_form.hide_on_submit = false
	_form.add_line("name", "Name")
	_form.add_folder("location", "Location", default_clone_folder())
	_add_branch_field()
	_add_starter_fields()
	_form.add_note("With a .gitignore or a README, the first commit is made for you.")
	_add_status()
	_form.validator = _validate_create.bind(false)
	_form.open()


## Initializes a folder that has files (`path`, or one chosen in the form).
func init_folder(path: String = "") -> void:
	_existing = true
	_form.begin("Initialize folder", "Initialize", _start_create.bind(true))
	_form.hide_on_submit = false
	_form.add_folder("location", "Folder", path)
	_add_branch_field()
	_add_starter_fields()
	_form.add_check("first_commit", "Commit the files that are there", true)
	_add_status()
	_form.validator = _validate_create.bind(true)
	_form.open()


## Initial branch, prefilled from git's global `init.defaultBranch` (else
## "main"), read again in case it changed since.
func _add_branch_field() -> void:
	_branch_prefill = Core.default_branch()
	_form.add_line("branch", "Initial branch", _branch_prefill, true)
	_default_branch_job = Core.load_default_branch()


## A fresh `init.defaultBranch` replaces the prefill unless it was edited.
func _on_default_branch_loaded() -> void:
	var line: LineEdit = _form.field("branch") as LineEdit
	var branch: String = Core.default_branch()
	if _branch_prefill.is_empty() or line == null or line.text != _branch_prefill:
		return
	_branch_prefill = branch
	if branch != line.text:
		line.text = branch
		_form.revalidate()


func running() -> bool:
	return _form_job != -1


func job_status() -> String:
	return _status.text if is_instance_valid(_status) else ""


func _add_starter_fields() -> void:
	_template = ""
	_template_button = Button.new()
	_template_button.icon = AppTheme.ARROW_DOWN
	_template_button.icon_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_template_button.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_template_button.text = tr(NO_TEMPLATE)
	_template_button.pressed.connect(_open_templates)
	_form.add_control("gitignore", ".gitignore", _template_button)
	_form.add_check("readme", "Add a README")


## The `.gitignore` templates under their button, those the folder's files
## suggest first.
func _open_templates() -> void:
	var folder: String = _create_path(_form.values(), _existing)
	_template_popover.open_below(_template_button, Core.gitignore_suggestions(folder), _template, true)


func _on_template_chosen(template: String) -> void:
	_template = template
	if _template_button != null:
		_template_button.text = template if not template.is_empty() else tr(NO_TEMPLATE)


## The `.gitignore` button and its popover (for tests).
func template_button() -> Button:
	return _template_button


func template_popover() -> GitignoreTemplatePopover:
	return _template_popover


func _add_status() -> void:
	var box: VBoxContainer = VBoxContainer.new()
	_status = Label.new()
	_status.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	box.add_child(_status)
	_progress = ProgressBar.new()
	_progress.show_percentage = false
	box.add_child(_progress)
	_form.add_control("status", "", box)
	_form.set_field_visible("status", false)


func _create_path(fields: Dictionary, existing: bool) -> String:
	var location: String = String(fields["location"]).strip_edges()
	return location if existing else location.path_join(String(fields["name"]).strip_edges())


func _validate_create(fields: Dictionary, existing: bool) -> String:
	if running():
		return ""
	if not existing and String(fields["name"]).strip_edges().is_empty():
		return "Enter a repository name."
	if String(fields["location"]).strip_edges().is_empty():
		return "Choose a folder." if existing else "Choose a location."
	var branch_error: String = Core.ref_name_error(String(fields["branch"]))
	if not branch_error.is_empty():
		return branch_error
	var path: String = _create_path(fields, existing)
	return Core.init_folder_error(path) if existing else Core.new_repository_path_error(path)


func _start_create(fields: Dictionary, existing: bool) -> void:
	if running():
		return
	var none: bool = _template.is_empty()
	var readme: bool = bool(fields["readme"])
	var options: Dictionary = {
		"initial_branch": String(fields["branch"]),
		"gitignore": _template,
		"readme": readme,
		"first_commit": bool(fields["first_commit"]) if existing else (readme or not none),
		"existing": existing,
	}
	var job: int = Core.create_repository(_create_path(fields, existing), options)
	if job < 0:
		_show_form_error(L10n.runtime_error(Core.start_error()))
		return
	_form_job = job
	_status.theme_type_variation = &"DimLabel"
	_status.text = tr("Initializing…") if existing else tr("Creating repository…")
	_form.set_field_visible("status", true)
	_set_form_busy(true)


func _set_form_busy(busy: bool) -> void:
	_form.get_ok_button().disabled = busy
	_form.get_cancel_button().text = tr("Cancel operation") if busy else tr("Cancel")
	if is_instance_valid(_progress):
		_progress.visible = busy
		# A new job starts indeterminate until git reports a percentage.
		_progress.indeterminate = busy
		_progress.value = 0
	if not busy:
		_form.revalidate()


func _show_form_error(message: String) -> void:
	if not is_instance_valid(_status):
		_toast_error("The git operation failed.", message)
		return
	_status.theme_type_variation = &"ErrorLabel"
	_status.text = tr(message)
	_form.set_field_visible("status", true)


func _on_form_canceled() -> void:
	if running():
		Core.cancel_repository_job(_form_job)
		_form.popup_centered.call_deferred()


func _on_field_changed(key: String) -> void:
	if key == "url" and _form.field("destination") != null:
		_follow_clone_url()


# --- Add existing folder and Scan -------------------------------------------

func add_existing() -> void:
	_pick_folder("Add existing folder", "", add_folder)


## A folder chosen or dropped: open it when it is in a repository, else
## offer to initialize it or scan inside.
func add_folder(path: String) -> void:
	_check(path, "", func(result: Dictionary) -> void:
		if not String(result.get("root", "")).is_empty():
			open_requested.emit(path)
			return
		var question: FormDialog = _question("Not a git repository", "Initialize here", &"FolderAdd",
				init_folder.bind(path))
		question.set_alternative("Scan inside", scan.bind(path))
		question.add_subject(&"Folder", _folder_name(path), [], "", "", path)
		question.open())


## Opens Scan for repositories: on the folder scanned last, or scanning
## `root` at once.
func scan(root: String = "") -> void:
	_scan.open(root)


# --- Entry actions ----------------------------------------------------------

## Change location: points entry `path` at another folder of the repository.
func relocate(path: String) -> void:
	var start: String = path if DirAccess.dir_exists_absolute(path) else path.get_base_dir()
	_pick_folder("Change location", start, relocate_to.bind(path))


## Change location to `chosen` (after the folder dialog).
func relocate_to(chosen: String, path: String) -> void:
	_check(chosen, path, func(result: Dictionary) -> void:
		var root: String = String(result.get("root", ""))
		if root.is_empty():
			_toast_error("Not a git repository", tr("“%s” is not in a git repository.") % chosen)
			return
		if int(result.get("same_root", -1)) == 0:
			var question: FormDialog = _question("Different repository", "Use anyway", &"Folder",
					_relocate.bind(path, root))
			question.add_subject(&"Folder", _folder_name(path), [{"text": tr("Different history"), "tone": &"warning"}],
					"→", _folder_name(root), root)
			question.open()
			return
		_relocate(path, root))


## Trust: adds entry `path`, which git refuses for its owner, to git's
## `safe.directory`; its summary is read again once that is done.
func trust(path: String) -> void:
	var job: int = Core.trust_folder(path)
	if job < 0:
		_toast_error("Cannot trust this folder", L10n.runtime_error(Core.start_error()))
		return
	_trusts[job] = true


func rename(path: String, current_name: String) -> void:
	_form.begin("Rename", "Rename", func(fields: Dictionary) -> void:
		Core.library_rename(path, String(fields["name"])))
	_form.hide_on_submit = true
	_form.add_note("Only the name gitbello shows changes; the folder stays as it is.")
	_form.add_line("name", "Name", current_name, false, path.replace("\\", "/").get_file())
	_form.open()


## Removes entry `path` from the list (never its files), with Undo; an open
## repository's tab closes, after asking.
func remove(path: String) -> void:
	if is_open.is_valid() and bool(is_open.call(path)):
		var question: FormDialog = _question("Remove from list", "Remove and close tab", &"Remove", func() -> void:
			if close_repo.is_valid():
				close_repo.call(path)
			_remove(path), true)
		question.add_subject(&"Folder", _folder_name(path), [{"text": tr("Open in a tab")}], "", "", path)
		question.add_note("Its files stay where they are.")
		question.open()
		return
	_remove(path)


## Clean up repositories…: a form with the entries whose folder is gone,
## looked for as it opens. All are ticked but those on a drive that is not
## connected; those on SSH hosts are left out.
func clean_up() -> void:
	_cleanup_list.clear()
	_begin_cleanup()
	_cleanup.add_subject(&"Folder", tr("Missing folders"), [{"text": tr("Checking…"), "busy": true}])
	_cleanup.validator = func(_values: Dictionary) -> String: return "Checking…"
	_cleanup.open()
	Core.load_missing_repos()


## The Clean up form (tests and visual scripts).
func cleanup_form() -> FormDialog:
	return _cleanup


func _begin_cleanup() -> void:
	_cleanup.begin("Clean up repositories", "Remove from list", _run_cleanup)
	_cleanup.narrow()
	_cleanup.set_ok_icon(AppTheme.icon(&"Remove"))


func _on_missing_repos() -> void:
	if not _cleanup.visible:
		return
	_cleanup_list = Core.missing_repos()
	_begin_cleanup()
	if _cleanup_list.is_empty():
		_cleanup.add_note("No missing folders")
		_cleanup.validator = func(_values: Dictionary) -> String: return "No missing folders"
	else:
		var paths: PackedStringArray = PackedStringArray()
		for entry: Dictionary in _cleanup_list:
			paths.append(String(entry["path"]))
		var labels: PackedStringArray = Paths.short_labels(paths)
		var items: Array[Dictionary] = []
		for i: int in _cleanup_list.size():
			var drive: String = String(_cleanup_list[i]["drive"])
			var facts: Array[Dictionary] = []
			if not drive.is_empty():
				facts.append({"text": tr("%s not connected") % drive, "tone": &"warning"})
			items.append({"key": "repo%d" % i, "value": drive.is_empty(), "icon": &"Folder", "text": labels[i],
				"tooltip": paths[i], "facts": facts})
		_cleanup.add_items(items)
		_cleanup.add_note("Files are not touched.")
		_cleanup.validator = _check_cleanup
	_cleanup.revalidate()
	_cleanup.fit()


func _checked_missing(values: Dictionary) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for i: int in _cleanup_list.size():
		if bool(values.get("repo%d" % i, false)):
			out.append(String(_cleanup_list[i]["path"]))
	return out


## The button counts what is ticked.
func _check_cleanup(values: Dictionary) -> String:
	var count: int = _checked_missing(values).size()
	_cleanup.ok_button_text = tr("Remove %d from list") % count if count > 0 else tr("Remove from list")
	return "" if count > 0 else "Nothing selected"


## Removes the ticked entries in one step, with one Undo; then the tabs that
## showed them close.
func _run_cleanup(values: Dictionary) -> void:
	var paths: PackedStringArray = _checked_missing(values)
	var removed: int = Core.library_remove_all(paths)
	if removed == 0:
		return
	if toasts != null:
		var title: String = tr("Removed %s from the list") % _folder_name(paths[0]) if removed == 1 \
				else tr("Removed %d repositories from the list") % removed
		toasts.show_success(title, func() -> void: Core.library_undo_remove())
	for path: String in paths:
		if is_open.is_valid() and bool(is_open.call(path)) and close_repo.is_valid():
			close_repo.call(path)


func set_pinned(path: String, pinned: bool) -> void:
	Core.library_pin(path, pinned)


func show_in_file_manager(path: String) -> void:
	OS.shell_show_in_file_manager(path)


func open_terminal(path: String) -> void:
	var error: String = Core.open_terminal(path)
	if not error.is_empty():
		_toast_error("Cannot open a terminal", L10n.launch_error(error))


func copy_path(path: String) -> void:
	DisplayServer.clipboard_set(path)


func _remove(path: String) -> void:
	if not Core.library_remove(path):
		return
	if toasts != null:
		toasts.show_success(tr("Removed %s from the list") % path.replace("\\", "/").get_file(),
				func() -> void: Core.library_undo_remove())


func _relocate(old: String, new: String) -> void:
	# The card shows the new folder.
	Core.library_relocate(old, new)


# --- Helpers ----------------------------------------------------------------

func _pick_folder(title_text: String, start: String, picked: Callable) -> void:
	var dialog: FileDialog = FileDialog.new()
	dialog.use_native_dialog = true
	dialog.access = FileDialog.ACCESS_FILESYSTEM
	dialog.file_mode = FileDialog.FILE_MODE_OPEN_DIR
	dialog.title = tr(title_text)
	if not start.is_empty():
		dialog.current_dir = start
	dialog.dir_selected.connect(func(path: String) -> void: picked.call(path))
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible:
			dialog.queue_free())
	add_child(dialog)
	dialog.popup_centered_ratio(0.6)


## Resolves folder `path` in the background (see `Core.check_location`),
## then calls `done` with the result.
func _check(path: String, expected_for: String, done: Callable) -> void:
	var job: int = Core.check_location(path, expected_for)
	if job < 0:
		_toast_error("Cannot open repository", L10n.runtime_error(Core.start_error()))
		return
	_checks[job] = done


## Starts a yes/no question whose OK (`ok_text`, with `icon`) runs `run`;
## name what it acts on with `add_subject`, then `open()` it.
func _question(title_text: String, ok_text: String, icon: StringName, run: Callable,
		danger: bool = false) -> FormDialog:
	_confirm.begin(title_text, ok_text, func(_values: Dictionary) -> void: run.call())
	_confirm.narrow()
	_confirm.set_ok_icon(AppTheme.icon(icon))
	if danger:
		_confirm.make_destructive()
	return _confirm


## A folder's last part, as Home names a repository.
static func _folder_name(path: String) -> String:
	return path.replace("\\", "/").trim_suffix("/").get_file()


func _toast_error(title_text: String, message: String) -> void:
	if toasts != null:
		toasts.show_toast(title_text, message)


## The commit-graph written after a clone failed (the clone itself is fine).
func _toast_commit_graph_error(path: String, error: Dictionary) -> void:
	if toasts == null:
		return
	var title: String = "%s: %s" % [path.replace("\\", "/").get_file(), tr("Cannot write the commit-graph")]
	toasts.show_toast(title, String(error.get("message", "")), String(error.get("stderr", "")), [],
			String(error.get("command", "")), int(error.get("run", 0)))


func _on_job_progress(job: int, _path: String, _label: String, percent: int, text: String) -> void:
	if _clones.has(job):
		_clones[job]["percent"] = percent
		_clones[job]["text"] = text
		clones_changed.emit()
	elif job == _form_job and is_instance_valid(_progress):
		_progress.indeterminate = percent < 0
		_progress.value = maxf(0.0, float(percent))


func _on_job_finished(job: int, path: String, label: String, ok: bool, error: Dictionary) -> void:
	if job == _default_branch_job:
		_default_branch_job = -1
		_on_default_branch_loaded()
		return
	if label == COMMIT_GRAPH_LABEL:
		if not ok:
			_toast_commit_graph_error(path, error)
		return
	if _trusts.erase(job):
		if not ok:
			_toast_error("Cannot trust this folder", String(error.get("message", "")))
		return
	if _checks.has(job):
		var done: Callable = _checks[job]
		_checks.erase(job)
		if ok:
			done.call(Core.location_result(job))
		else:
			_toast_error("Cannot open repository", String(error.get("message", "")))
		return
	if _clones.has(job):
		if ok:
			_clones.erase(job)
			clones_changed.emit()
			clone_finished.emit(path)
		else:
			_clones[job]["error"] = clone_error(error)
			_clones[job]["kind"] = String(error.get("kind", ""))
			var details: String = String(error.get("stderr", "")).strip_edges()
			_clones[job]["details"] = details if not details.is_empty() else clone_error(error)
			clones_changed.emit()
		return
	if job != _form_job:
		return
	_form_job = -1
	_set_form_busy(false)
	if ok:
		_form.hide()
		open_requested.emit(path)
	else:
		_show_form_error(String(error.get("message", "The git operation failed.")))


func _on_job_cancelled(job: int, _path: String, _label: String) -> void:
	if job == _default_branch_job:
		_default_branch_job = -1
	_checks.erase(job)
	_trusts.erase(job)
	if _clones.erase(job):
		clones_changed.emit()
	elif job == _form_job:
		_form_job = -1
		_set_form_busy(false)
		_form.set_field_visible("status", false)
