class_name PendingTab
extends Control
## A saved repository tab not opened yet at launch (docs/STARTUP.md): its tab
## shows the folder's name and the spinner, and its page the loading line,
## until `Main` opens it (the shown tab first, then the others one by one).

## The saved path (a repository or one of its worktrees).
var path: String = ""
var _line: LoadingIndicator = LoadingIndicator.new()
var _line_started: int = -1


func _init(saved_path: String = "", line_started: int = -1) -> void:
	path = saved_path
	_line_started = line_started
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_line)


func _ready() -> void:
	_line.show_loading(false, "", _line_started)


## The tab's title until it opens: the folder's name.
func title() -> String:
	return title_of(path)


## The title of saved path `saved_path`'s tab until it opens.
static func title_of(saved_path: String) -> String:
	return saved_path.replace("\\", "/").trim_suffix("/").get_file()


## Whether saved path `saved_path` comes back at launch: a folder that still
## exists, or a location on an SSH host. The host is not asked here: its tab
## opens like the others and waits for it (docs/SSH.md).
static func comes_back(saved_path: String) -> bool:
	return not host_of(saved_path).is_empty() or DirAccess.dir_exists_absolute(saved_path)


## The host chip of saved path `saved_path`'s tab, "" for a local folder.
static func host_of(saved_path: String) -> String:
	return String(Core.ssh_location(saved_path).get("name", ""))


## The loading line, for tests.
func line() -> LoadingIndicator:
	return _line
