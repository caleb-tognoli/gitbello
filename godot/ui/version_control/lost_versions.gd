class_name LostVersions
extends RefCounted
## Says once that a version (a deleted branch or tag) is gone, for the views
## of a worktree that read it (Search and Files, which find out at different
## times).

## The versions said to be gone, until one is read again.
var _said: Dictionary[String, bool] = {}


## A toast that `spec` (a full ref name) called `version_name` is gone, unless
## another view said so.
func say(feedback: Feedback, spec: String, version_name: String) -> void:
	if _said.has(spec) or feedback == null or feedback.toasts == null:
		return
	_said[spec] = true
	feedback.toasts.show_toast(TranslationServer.translate("%s is gone") % ShortHash.cut(version_name), "")


## A view reads `spec` (again): it is there.
func found(spec: String) -> void:
	_said.erase(spec)
