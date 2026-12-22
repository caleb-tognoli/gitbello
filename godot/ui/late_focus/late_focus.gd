class_name LateFocus
extends RefCounted
## Focuses a control at the end of the frame, once a popover or page that
## just opened has settled. By then the control can be gone or out of the
## window (its rows refilled, the popover closed): then nothing happens,
## where a bare `grab_focus.call_deferred()` logs an error.

## Focuses `control` later; with `quiet`, without the focus outline until a
## key moves it.
static func grab(control: Control, quiet: bool = false) -> void:
	_grab.call_deferred(control.get_instance_id(), quiet)


static func _grab(id: int, quiet: bool) -> void:
	var control: Control = instance_from_id(id) as Control
	if control != null and control.is_inside_tree():
		control.grab_focus(quiet)
