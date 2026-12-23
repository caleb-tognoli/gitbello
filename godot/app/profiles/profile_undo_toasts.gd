class_name ProfileUndoToasts
extends Node
## The Undo toasts of Use as global, Remove and Use <label> (UX.md Commit
## identity), kept by the main window so closing Commit profiles before a
## change finishes still shows its toast. `track` names a job's change; once
## `Core.profile_undo_ready` says it finished, a toast with Undo shows; a
## failure shows git's error instead.

var toasts: Toasts = null
## Each running change's toast text, by job id.
var _texts: Dictionary[int, String] = {}


func _ready() -> void:
	Core.profile_undo_ready.connect(_on_undo_ready)
	Core.repository_job_finished.connect(_on_job_finished)


## Shows `text` with Undo once job `job` finished (does nothing for -1).
func track(job: int, text: String) -> void:
	if job >= 0:
		_texts[job] = text


## Whether a toast is still waiting for job `job` (for tests).
func is_tracking(job: int) -> bool:
	return _texts.has(job)


func _on_undo_ready(job: int) -> void:
	if not _texts.has(job) or toasts == null:
		return
	var text: String = _texts[job]
	_texts.erase(job)
	toasts.show_success(text, func() -> void: Core.undo_profiles(job))


func _on_job_finished(job: int, _path: String, _label: String, ok: bool, error: Dictionary) -> void:
	if ok or not _texts.has(job):
		return
	_texts.erase(job)
	if toasts != null:
		toasts.show_toast(tr("Cannot change commit profiles"), String(error.get("title", "")),
				String(error.get("stderr", "")), [], String(error.get("command", "")), int(error.get("run", 0)))
