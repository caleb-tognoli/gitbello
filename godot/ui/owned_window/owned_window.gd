class_name OwnedWindow
extends RefCounted
## Keeps a window that does not block the main window (Ignore rules…, Tags…,
## Remotes…) above it until it closes. On Windows Godot makes a window owned
## by its parent only while it is exclusive, so a click in the main window
## covers any other; `Core.set_window_owner` sets the owner instead. Linux and
## macOS keep a transient window above its parent on their own.
##
## A form these windows open belongs to the main window, which gets the focus
## when the form closes: `FormDialog` hands it back to the window it was opened
## from (`focused`).

const GROUP: StringName = &"owned_windows"


## Keeps `window`, just shown, above the main window. Its native window is made
## anew each time it shows, so call this after every popup.
static func keep_above(window: Window) -> void:
	window.add_to_group(GROUP)
	var root: Window = window.get_tree().root
	if window == root or window.is_embedded():
		return
	Core.set_window_owner(TitleRow.window_handle(window), TitleRow.window_handle(root))


## The kept window that has the focus, or null.
static func focused(tree: SceneTree) -> Window:
	for node: Node in tree.get_nodes_in_group(GROUP):
		var window: Window = node as Window
		if window != null and window.visible and window.has_focus():
			return window
	return null
