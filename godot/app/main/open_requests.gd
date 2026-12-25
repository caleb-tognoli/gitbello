class_name OpenRequests
extends Node
## Opens what launches of gitbello ask for (docs/COMMAND.md): this one's own
## arguments, then those of later launches, which hand their request to the
## window already open and end. A dialog left open holds them back: what it
## asks about must not change under it. Child of `Main`.

## How long a repository may take to open before its file or comparison is
## given up (its tab stays, showing what is wrong).
const OPEN_WAIT_MSEC: int = 30_000

## Opens a repository's tab: `(path) -> RepoTab`, null when it can't.
var open_repo: Callable = Callable()
## Brings the window to the front (tests replace it).
var come_forward: Callable = _come_forward

## Whether something else holds requests back (a question's answer that is
## still saving).
var is_held: Callable = func() -> bool: return false

## How many requests to open something came since the app started.
var _count: int = 0
var _waiting: Array[Dictionary] = []
var _opening: bool = false


func _process(_delta: float) -> void:
	var asked: Array[Dictionary] = Core.take_open_requests()
	if not asked.is_empty():
		add(asked)
	if _waiting.is_empty() or _opening or is_blocked():
		return
	_opening = true
	await _open(_waiting.pop_front())
	_opening = false


## Takes `asked` (`Core.take_open_requests`): the window comes forward now,
## each opens once nothing is in its way.
func add(asked: Array[Dictionary]) -> void:
	come_forward.call()
	for request: Dictionary in asked:
		if String(request["kind"]) != "focus":
			_waiting.append(request)
			_count += 1


## How many requests to open something came since the app started.
func request_count() -> int:
	return _count


## Whether a dialog is open over the window (menus and popovers don't
## count, nor do the windows that let the main one be used).
func is_blocked() -> bool:
	if bool(is_held.call()):
		return true
	for node: Node in get_tree().root.find_children("*", "Window", true, false):
		var window: Window = node as Window
		if window.visible and window.exclusive and not window is Popup:
			return true
	return false


func _open(request: Dictionary) -> void:
	var page: RepoTab = open_repo.call(String(request["repo"])) as RepoTab
	var kind: String = String(request["kind"])
	if page == null or kind == "repo":
		return
	var view: WorktreeView = page.active_view()
	var deadline: int = Time.get_ticks_msec() + OPEN_WAIT_MSEC
	while is_instance_valid(view) and (view.session == null or not view.session.is_ready()):
		if (page.has_error() and not page.awaits_host()) or Time.get_ticks_msec() > deadline:
			return
		await get_tree().process_frame
	if not is_instance_valid(view):
		return
	var file: String = String(request.get("file", ""))
	var line: int = int(request.get("line", 0))
	match kind:
		"file":
			view.open_in_files(file, "", line)
		"history":
			view.open_file_history(file)
		"blame":
			view.open_file_history(file, "", "", line - 1)
		"compare":
			var right: String = String(request["right"])
			view.open_compare(String(request["left"]), right, right.is_empty(), String(request["mode"]))


func _come_forward() -> void:
	var window: Window = get_window()
	var id: int = window.get_window_id()
	if Core.come_forward(DisplayServer.window_get_native_handle(DisplayServer.WINDOW_HANDLE, id)):
		return
	if window.mode == Window.MODE_MINIMIZED:
		window.mode = Window.MODE_WINDOWED
	DisplayServer.window_move_to_foreground(id)
