class_name HostFolders
extends Node
## The folders of an SSH host as completion rows (docs/SSH.md): a field
## holding a host path asks for the folder being typed in, and once the host
## answers its rows complete the name after the last `/`, repositories
## marked. Open on SSH host…, Clone and Scan share it.

## The host answered: `rows` has the folders of what was asked last.
signal listed()

## Typing pauses this long before the host is asked.
const DEBOUNCE_SEC: float = 0.35

## Folders of `_dir` on `_host`: `[{name, repo}…]`.
var _folders: Array = []
var _host: String = ""
var _dir: String = ""
var _job: int = -1
## The host and what was typed, asked for by `ask`, and the host and folder
## `_job` lists.
var _wanted: Array[String] = ["", ""]
var _asked: Array[String] = ["", ""]
var _timer: Timer = Timer.new()


func _ready() -> void:
	_timer.one_shot = true
	_timer.wait_time = DEBOUNCE_SEC
	_timer.timeout.connect(ask_now)
	add_child(_timer)
	Core.repository_job_finished.connect(_on_job_finished)


## Forgets what was listed (a form opens).
func clear() -> void:
	_timer.stop()
	_folders = []
	_host = ""
	_dir = ""
	_job = -1


## Drops what was asked and has not come yet.
func stop() -> void:
	_timer.stop()
	_job = -1


## Lists the folder `typed` is in on `host`, once the typing pauses.
func ask(host: String, typed: String) -> void:
	_wanted = [host, typed]
	_timer.start()


## Lists it now (tests and visual scripts skip the pause).
func ask_now() -> void:
	_timer.stop()
	var host: String = _wanted[0]
	if host.is_empty():
		return
	var dir: String = split(_wanted[1])[0]
	if host == _host and dir == _dir:
		listed.emit()
		return
	_asked = [host, dir]
	_job = Core.ssh_folders(host, dir)


## The completion rows for `typed` on `host`: none until its folder is listed,
## nor when the only one is what was typed.
func rows(host: String, typed: String) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	var parts: PackedStringArray = split(typed)
	if host != _host or parts[0] != _dir:
		return out
	for folder: Dictionary in _folders:
		var folder_name: String = String(folder["name"])
		if folder_name.begins_with(".") and not parts[1].begins_with("."):
			continue
		if not parts[1].is_empty() and not folder_name.containsn(parts[1]):
			continue
		var repo: bool = bool(folder["repo"])
		out.append({"token": join(parts[0], folder_name) + "/", "key": "", "value": "", "text": folder_name,
			"icon": &"GitBranch" if repo else &"Folder", "detail": tr("Repository") if repo else ""})
	if out.size() == 1 and String(out[0]["text"]) == parts[1]:
		out.clear()
	return out


## `typed` as the folder to list and the name being typed in it:
## `/srv/gi` → `["/srv", "gi"]`, `~/` → `["~", ""]`, `` → `["~", ""]`.
static func split(typed: String) -> PackedStringArray:
	var slash: int = typed.rfind("/")
	if slash < 0:
		return PackedStringArray(["~", typed if typed != "~" else ""])
	var dir: String = typed.substr(0, slash)
	return PackedStringArray([dir if not dir.is_empty() else "/", typed.substr(slash + 1)])


## The host path of `folder_name` in `dir`.
static func join(dir: String, folder_name: String) -> String:
	return dir + folder_name if dir.ends_with("/") else dir + "/" + folder_name


func _on_job_finished(job: int, _path: String, _label: String, _ok: bool, _error: Dictionary) -> void:
	if job != _job:
		return
	_job = -1
	var result: Dictionary = Core.ssh_result(job)
	if String(result.get("kind", "")) == "folders":
		_folders = result["folders"]
		_host = _asked[0]
		_dir = _asked[1]
		listed.emit()
