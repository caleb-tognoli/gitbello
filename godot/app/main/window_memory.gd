class_name WindowMemory
extends RefCounted
## The app window's size, position and maximized state, saved on quit and
## restored at launch (app-wide UI state, `KEY`). Only the app as launched
## uses it: tests and screenshot scripts that put `Main` in their own scene
## keep their window where they put it.

const KEY: String = "gitbello:window"
## How much of the window's top edge must be on a screen for the saved place
## to count (the title bar, to drag it back): this tall, and as wide as the
## window or `GRIP_WIDTH`, whichever is less.
const GRIP_HEIGHT: int = 32
const GRIP_WIDTH: int = 120

## The window's last windowed rect: what un-maximizing goes back to.
var _windowed: Rect2i = Rect2i()
var _window: Window = null


## Puts `window` where it was when the app last quit (nothing saved: as it
## is) and starts following its windowed rect. Call before the UI scale is
## worked out, which depends on the screen it lands on.
func restore(window: Window) -> void:
	_window = window
	var saved: Dictionary = Core.repo_ui_state(KEY)
	if saved.has("w") and saved.has("h"):
		var rect: Rect2i = Rect2i(int(saved.get("x", 0)), int(saved.get("y", 0)), int(saved["w"]), int(saved["h"]))
		rect = fit(rect, _screens(), DisplayServer.screen_get_usable_rect(DisplayServer.get_primary_screen()),
				window.min_size)
		window.mode = Window.MODE_WINDOWED
		_place(window, rect)
		if int(saved.get("maximized", 0)) != 0:
			window.mode = Window.MODE_MAXIMIZED
	_windowed = Rect2i(window.position, window.size)
	window.size_changed.connect(follow)


## Gives `window` the client size and place of `rect`. Godot places a window
## by its system frame; with the title row's frame hook (`TitleRow`) the
## client also covers the caption, so the first try lands off by its height:
## the second takes that back.
static func _place(window: Window, rect: Rect2i) -> void:
	var id: int = window.get_window_id()
	window.size = rect.size
	var grown: Vector2i = DisplayServer.window_get_size(id) - rect.size
	if grown != Vector2i.ZERO:
		window.size = rect.size - grown
	window.position = rect.position
	var moved: Vector2i = DisplayServer.window_get_position(id) - rect.position
	if moved != Vector2i.ZERO:
		window.position = rect.position - moved


## Saves the window's state (on quit).
func save() -> void:
	if _window == null:
		return
	follow()
	var mode: Window.Mode = _window.mode
	var maximized: bool = mode in [Window.MODE_MAXIMIZED, Window.MODE_FULLSCREEN, Window.MODE_EXCLUSIVE_FULLSCREEN]
	var values: Dictionary[String, int] = {"x": _windowed.position.x, "y": _windowed.position.y,
			"w": _windowed.size.x, "h": _windowed.size.y, "maximized": 1 if maximized else 0}
	for name: String in values:
		Core.set_repo_ui_state(KEY, name, values[name])


## Remembers the window's rect while it is windowed: on a resize, and on a
## move (`Main` forwards `NOTIFICATION_WM_POSITION_CHANGED`), so maximizing
## after a move comes back where it was moved to.
func follow() -> void:
	if _window != null and _window.mode == Window.MODE_WINDOWED:
		_windowed = Rect2i(_window.position, _window.size)


## Where a window saved at `rect` opens, given the `screens`' usable rects:
## `rect` itself when its top edge is on one of them (shrunk into that
## screen if it has become too big for it); else its size, shrunk to fit
## `primary` (never below `min_size` unless `primary` is smaller), centred on
## `primary`.
static func fit(rect: Rect2i, screens: Array[Rect2i], primary: Rect2i, min_size: Vector2i) -> Rect2i:
	var grip: Rect2i = Rect2i(rect.position, Vector2i(rect.size.x, GRIP_HEIGHT))
	var needed: int = mini(rect.size.x, GRIP_WIDTH)
	for screen: Rect2i in screens:
		var shown: Rect2i = screen.intersection(grip)
		if shown.size.y < GRIP_HEIGHT or shown.size.x < needed:
			continue
		if rect.size.x <= screen.size.x and rect.size.y <= screen.size.y:
			return rect
		var shrunk: Vector2i = rect.size.min(screen.size)
		return Rect2i(rect.position.clamp(screen.position, screen.end - shrunk), shrunk)
	var size: Vector2i = rect.size.max(min_size).min(primary.size)
	var margin: Vector2i = primary.size - size
	return Rect2i(primary.position + Vector2i(floori(margin.x / 2.0), floori(margin.y / 2.0)), size)


static func _screens() -> Array[Rect2i]:
	var out: Array[Rect2i] = []
	for screen: int in DisplayServer.get_screen_count():
		out.append(DisplayServer.screen_get_usable_rect(screen))
	return out
