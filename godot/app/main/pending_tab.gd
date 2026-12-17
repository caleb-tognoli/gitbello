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
	return path.replace("\\", "/").trim_suffix("/").get_file()


## The loading line, for tests.
func line() -> LoadingIndicator:
	return _line
