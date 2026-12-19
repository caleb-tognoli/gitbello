class_name Feedback
extends Node
## How running and finished git jobs show (UX.md Feedback). Operations
## report the jobs they start with `track`:
## - started from a control (`Actions.origin()`), the control shows the
##   progress and is disabled until the job ends;
## - started from a shortcut, the palette or a menu, a progress toast shows it
##   and turns into the result;
## - a success ends with a short toast only when it offers Undo or nothing
##   on screen shows the result (callers pass no `done` text otherwise);
##   errors get their own toast from `Core.git_error`;
## - a success toast's Undo is tied to the undo entry its job pushed: the
##   toast closes as soon as that entry is undone (Edit → Undo or any other
##   path) or dropped.
## It also knows which repositories are busy (for the tab spinner) and when
## each was last fetched.

## A repository's jobs started or ended (for the tab spinner).
signal busy_changed(session: RepoSession)

## Jobs that count as the repository being busy, and how their progress reads.
const VERBS: Dictionary[String, String] = {
	"fetch": "Fetching",
	"pull": "Pulling",
	"fast-forward branches": "Fast-forwarding",
	"push": "Pushing",
	"push tag": "Pushing tag",
	"push tags": "Pushing tags",
	"fetch tag": "Fetching tag",
	"delete remote tag": "Deleting tag",
	"checkout": "Checking out",
	"shelve": "Shelving",
	"restore shelf": "Restoring the shelf",
	"restore shelf file": "Restoring the shelved file",
	"discard shelf file": "Discarding the shelved file",
	"restore line endings": "Restoring line endings",
	"restore bom": "Restoring BOM",
	"cherry-pick": "Cherry-picking",
	"revert": "Reverting",
	"reset": "Resetting",
	"abort": "Aborting",
	"merge": "Merging",
	"rebase": "Rebasing",
	"undo rebase": "Undoing the rebase",
	"edit history": "Editing history",
	"continue": "Continuing",
	"skip": "Skipping the commit",
	"undo commit": "Undoing the commit",
	"commit": "Committing",
	"new task": "Creating the worktree",
	"clean up worktrees": "Cleaning up",
	"add worktree": "Adding the worktree",
	"remove worktree": "Removing the worktree",
}


class Tracked:
	extends RefCounted
	var session: RepoSession
	var job: int
	var doing: String
	## The caption on a busy button ("Pushing"), `doing` when empty.
	var short: String
	var done: String
	var origin: Control = null
	## The progress toast, when there is no origin.
	var toast: PanelContainer = null
	## Called with `ok` when the job ends (follow-ups like push after pull).
	var then: Callable = Callable()
	## Undo for the success toast.
	var undo: Callable = Callable()
	## What the job is about, a row each under the toast's title (`[{icon, text}]`).
	var names: Array[Dictionary] = []


var toasts: Toasts = null

## Running jobs per session, by id, with their labels (any job in `VERBS`).
var _running: Dictionary[RepoSession, Dictionary] = {}
var _tracked: Array[Tracked] = []
## Unix time of the last successful fetch, per repository path.
var _fetched: Dictionary[String, int] = {}
## Success toasts whose Undo takes back an undo entry: `{panel, session, job}`,
## where `job` pushed the entry (`RepoSession.undo_live`).
var _undo_toasts: Array[Dictionary] = []


## Follows the jobs of `session` until it leaves the tree.
func watch(session: RepoSession) -> void:
	if _running.has(session):
		return
	_running[session] = {}
	session.job_started.connect(_on_started.bind(session))
	session.job_progress.connect(_on_progress.bind(session))
	session.job_finished.connect(_on_finished.bind(session))
	session.job_cancelled.connect(_on_cancelled.bind(session))
	session.tree_exiting.connect(_forget.bind(session))


## Reports job `job` of `session` (no-op when it did not start, -1). `doing`
## shows while it runs ("Pushing tag v1…"), `done` when it succeeded
## ("Pushed tag v1 to origin"; empty for no success toast, when the result
## shows elsewhere). The progress goes to `origin`, else to
## `Actions.origin()`, else to a toast. A busy button says only `short`
## ("Pushing…") when given, with the rest in its tooltip. `names`
## (`[{icon, text}]`) say what the job is about ("Deleting branch" names the
## branch), a row each under the toast's title, or in the busy button's
## tooltip.
func track(session: RepoSession, job: int, doing: String, done: String = "",
		origin: Control = null, then: Callable = Callable(), undo: Callable = Callable(),
		short: String = "", names: Array[Dictionary] = []) -> void:
	if job < 0 or session == null:
		if then.is_valid():
			then.call(false)
		return
	var item: Tracked = Tracked.new()
	item.session = session
	item.job = job
	item.doing = tr(doing)
	item.short = tr(short) if not short.is_empty() else item.doing
	item.done = tr(done)
	item.then = then
	item.undo = undo
	item.names = names
	item.origin = origin if origin != null else Actions.origin()
	_tracked.append(item)
	if item.origin != null:
		_set_busy(item.origin, true, item.short + "…", -1, item.doing + "…" + _named(item))
	elif toasts != null:
		item.toast = toasts.show_progress(item.doing + "…", func() -> void: session.cancel_job(job), names)


## Whether `session` runs a job in `VERBS`.
func is_busy(session: RepoSession) -> bool:
	return _running.has(session) and not (_running[session] as Dictionary).is_empty()


## Whether any job of `sessions` is running.
func any_busy(sessions: Array[RepoSession]) -> bool:
	for s: RepoSession in sessions:
		if is_busy(s):
			return true
	return false


## Cancels the newest tracked job of `session`. Returns whether there was one.
func cancel_latest(session: RepoSession) -> bool:
	for i: int in range(_tracked.size() - 1, -1, -1):
		if _tracked[i].session == session:
			return session.cancel_job(_tracked[i].job)
	return false


## Seconds since `repo_path` was last fetched in this run, or -1.
func seconds_since_fetch(repo_path: String) -> int:
	if not _fetched.has(repo_path):
		return -1
	return int(Time.get_unix_time_from_system()) - _fetched[repo_path]


func tracked_count() -> int:
	return _tracked.size()


func _on_started(id: int, label: String, session: RepoSession) -> void:
	if VERBS.has(label):
		(_running[session] as Dictionary)[id] = label
		busy_changed.emit(session)
	# Undoing pops the entry before its job starts.
	_close_undone(session)


func _on_progress(id: int, _label: String, percent: int, text: String, session: RepoSession) -> void:
	var item: Tracked = _find(session, id)
	if item == null:
		return
	var shown: String = item.doing + "…" + ("  " + text if not text.is_empty() else "")
	if item.origin != null:
		_set_busy(item.origin, true, item.short + "…", percent,
				item.doing + "…" + _named(item) + ("
" + text if not text.is_empty() else ""))
	elif item.toast != null:
		toasts.update_progress(item.toast, shown, percent)


func _on_finished(id: int, label: String, ok: bool, _error: Dictionary, session: RepoSession) -> void:
	if ok and (label == "fetch" or label == "auto-fetch"):
		_fetched[session.repo_path()] = int(Time.get_unix_time_from_system())
	_end(session, id, ok)
	# A job's result can pop an entry (a shelf's undo) or push one over a
	# stack's cap.
	_close_undone(session)


func _on_cancelled(id: int, _label: String, session: RepoSession) -> void:
	_end(session, id, false)
	_close_undone(session)


func _end(session: RepoSession, id: int, ok: bool) -> void:
	if _running.has(session) and (_running[session] as Dictionary).erase(id):
		busy_changed.emit(session)
	var item: Tracked = _find(session, id)
	if item == null:
		return
	_tracked.erase(item)
	if item.origin != null and is_instance_valid(item.origin):
		_set_busy(item.origin, false, "", -1, "")
	var text: String = item.done if ok else ""
	var shown: PanelContainer = null
	if item.toast != null:
		shown = toasts.finish_progress(item.toast, text, item.undo)
	elif not text.is_empty() and toasts != null:
		shown = toasts.show_success(text, item.undo, "Undo", item.names)
	if shown != null and item.undo.is_valid() and session.undo_live(id):
		_undo_toasts.append({"panel": shown, "session": session, "job": id})
	if item.then.is_valid():
		item.then.call(ok)


## `item`'s names for a busy button's tooltip: a line each, or "".
static func _named(item: Tracked) -> String:
	var out: String = ""
	for entry: Dictionary in item.names:
		out += "\n" + String(entry["text"])
	return out


func _forget(session: RepoSession) -> void:
	_running.erase(session)
	_undo_toasts.assign(_undo_toasts.filter(func(tie: Dictionary) -> bool: return tie["session"] != session))
	for item: Tracked in _tracked.duplicate():
		if item.session == session:
			_tracked.erase(item)
			if item.toast != null and toasts != null:
				toasts.finish_progress(item.toast)


## Closes `panel`, a success toast with Undo shown for `session`'s job
## `job`, once that job's undo entry is gone (Edit → Undo took it back).
func tie_undo(session: RepoSession, job: int, panel: PanelContainer) -> void:
	if panel != null and session != null and session.undo_live(job):
		_undo_toasts.append({"panel": panel, "session": session, "job": job})


## Closes the Undo toasts whose undo entry is gone, and forgets toasts
## already closed. Any session's job can take an entry back: a worktree move
## is undone from whichever worktree is shown.
func _close_undone(_session: RepoSession) -> void:
	for tie: Dictionary in _undo_toasts.duplicate():
		# Closed toasts are freed: check before casting.
		if not is_instance_valid(tie["panel"]) or (tie["panel"] as Node).is_queued_for_deletion():
			_undo_toasts.erase(tie)
		elif not (tie["session"] as RepoSession).undo_live(int(tie["job"])):
			_undo_toasts.erase(tie)
			toasts.close_toast(tie["panel"] as PanelContainer)


func _find(session: RepoSession, id: int) -> Tracked:
	for item: Tracked in _tracked:
		if item.session == session and item.job == id:
			return item
	return null


## A control showing a job: one with `set_busy(busy, text, percent, detail)`
## draws it itself; a plain button is disabled while the job runs.
static func _set_busy(control: Control, busy: bool, text: String, percent: int, detail: String) -> void:
	if not is_instance_valid(control):
		return
	if control.has_method(&"set_busy"):
		control.call(&"set_busy", busy, text, percent, detail)
	elif control is BaseButton:
		(control as BaseButton).disabled = busy
