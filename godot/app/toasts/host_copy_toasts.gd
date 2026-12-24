class_name HostCopyToasts
extends Node
## The toasts of files on SSH hosts opened in apps on this computer
## (docs/SSH.md, Opening files in apps). A save the host takes says nothing;
## a toast asks about one it did not take: a file that changed or is gone on
## the host, a send that failed, a host out of reach, saves an earlier run
## did not send. Each toast stands for a copy, or for a host's copies that
## wait together, and stays until its copies are sent or given up; × puts it
## off until the next save. What the user chose ends with an Undo.

## Names a toast lists before "and N more".
const MAX_NAMES: int = 4

var toasts: Toasts = null

## Toast key -> `{panel, state, look (what it says), asked (by copy)}`. A
## toast closed with × keeps its entry: it comes back when asked again.
var _shown: Dictionary[String, Dictionary] = {}
## Undo toasts: `{panel, undo}`.
var _undos: Array[Dictionary] = []
## Trust jobs running, with the copies to send once done.
var _trusting: Dictionary[int, PackedStringArray] = {}


func _ready() -> void:
	Core.host_copies_changed.connect(update)
	Core.host_copies_done.connect(_on_done)
	Core.repository_job_finished.connect(_on_job_finished)
	update()


## Shows, changes and closes toasts as the copies stand now.
func update() -> void:
	if toasts == null:
		return
	var groups: Dictionary[String, Dictionary] = _groups()
	for key: String in _shown.keys():
		if not groups.has(key):
			_close(key)
	for key: String in groups:
		_show(key, groups[key])
	for tie: Dictionary in _undos.duplicate():
		if not is_instance_valid(tie["panel"]):
			_undos.erase(tie)
		elif not Core.host_copies_undo_live(int(tie["undo"])):
			_undos.erase(tie)
			toasts.close_toast(tie["panel"] as PanelContainer)


# Toast key -> `{state, copies}`: a toast per copy to decide about, one per
# host for those waiting for it and one for those never sent.
func _groups() -> Dictionary[String, Dictionary]:
	var out: Dictionary[String, Dictionary] = {}
	for copy: Dictionary in Core.host_copies():
		var state: String = String(copy["state"])
		if state == "sending":
			continue
		var key: String = "%s|%s" % [state, copy["host"]] if state in ["waiting", "held"] else String(copy["id"])
		if not out.has(key):
			out[key] = {"state": state, "copies": [] as Array[Dictionary]}
		(out[key]["copies"] as Array[Dictionary]).append(copy)
	return out


func _show(key: String, group: Dictionary) -> void:
	var state: String = group["state"]
	var copies: Array[Dictionary] = group["copies"]
	var ids: PackedStringArray = PackedStringArray()
	var files: PackedStringArray = PackedStringArray()
	var asked: Dictionary[String, int] = {}
	for copy: Dictionary in copies:
		asked[String(copy["id"])] = int(copy["asked"])
		ids.append(String(copy["id"]))
		files.append(String(copy["name"]))
	var error: Dictionary = copies[0]["error"]
	var look: String = "\n".join([state, "\n".join(ids), String(error.get("class", "")), String(error.get("stderr", ""))])
	var at: int = -1
	if _shown.has(key):
		var old: Dictionary = _shown[key]
		var same: bool = String(old["look"]) == look
		if _is_open(old["panel"]):
			if same:
				old["asked"] = asked
				return
			at = (old["panel"] as Node).get_index()
		elif state == String(old["state"]) and not _asks_again(old["asked"], asked):
			old["look"] = look
			return
		_close(key)
	var panel: PanelContainer = _open(state, copies[0], ids, files, error)
	if at >= 0:
		toasts.replace_at(panel, at)
	_shown[key] = {"panel": panel, "look": look, "asked": asked, "state": state}


static func _asks_again(before: Dictionary[String, int], now: Dictionary[String, int]) -> bool:
	for id: String in now:
		if now[id] > before.get(id, -1):
			return true
	return false


func _open(state: String, copy: Dictionary, ids: PackedStringArray, files: PackedStringArray,
		error: Dictionary) -> PanelContainer:
	var file: String = copy["name"]
	var host: String = copy["host"]
	var again: Callable = Core.send_host_copies.bind(ids)
	var discard: Dictionary = {"label": "Discard", "run": Core.discard_host_copies.bind(ids)}
	match state:
		"changed":
			return toasts.show_toast(tr("%s changed on %s") % [file, host], "", "",
					[{"label": "Overwrite", "run": Core.force_host_copy.bind(ids[0], true)}, discard])
		"gone":
			return toasts.show_toast(tr("%s is no longer on %s") % [file, host], "", "",
					[{"label": "Recreate", "run": Core.force_host_copy.bind(ids[0], false)}, discard])
		"no_worktree":
			return toasts.show_toast(tr("The worktree of %s is no longer on %s") % [file, host], "", "",
					[{"label": "Try again", "run": again}, discard])
		"failed":
			# The title names the file.
			var why: String = String(error.get("message", "")).trim_prefix("%s:%s: " % [host, copy["path"]])
			return toasts.show_toast(tr("Could not send %s to %s") % [file, host], why.left(1).to_upper() + why.substr(1),
					String(error.get("stderr", "")), [{"label": "Try again", "run": again}, discard],
					String(error.get("command", "")))
		"held":
			var title: String = tr("1 file not sent to %s") % host if files.size() == 1 \
					else tr("%d files not sent to %s") % [files.size(), host]
			return toasts.show_toast(title, "", "", [{"label": "Send", "run": again}, discard], "", 0, _names(files))
	var waiting: String = tr("1 file waiting for %s") % host if files.size() == 1 \
			else tr("%d files waiting for %s") % [files.size(), host]
	var kind: String = String(error.get("class", ""))
	var fix: Dictionary = {"label": "Retry", "run": again}
	if kind == "unknown_host_key":
		fix = {"label": "Trust", "run": _trust.bind(host, String(error.get("fingerprint", "")), ids)}
	return toasts.show_toast(waiting, "" if kind in ["", "unreachable"] else HostChip.error_text(error),
			HostChip.error_tooltip(error), [fix], "", 0, _names(files))


func _trust(host: String, fingerprint: String, ids: PackedStringArray) -> void:
	_trusting[Core.trust_ssh_host(host, fingerprint)] = ids


func _on_job_finished(job: int, _path: String, _label: String, _ok: bool, _error: Dictionary) -> void:
	if _trusting.has(job):
		Core.send_host_copies(_trusting[job])
		_trusting.erase(job)


func _on_done(done: Dictionary) -> void:
	if toasts == null:
		return
	var files: PackedStringArray = done["names"]
	var host: String = done["host"]
	var file: String = files[0] if not files.is_empty() else ""
	var undo: int = done["undo"]
	var text: String = ""
	match String(done["action"]):
		"sent":
			text = tr("Sent %s to %s") % [file, host] if files.size() == 1 else tr("Sent %d files to %s") % [files.size(), host]
		"overwrite":
			text = tr("Overwrote %s on %s") % [file, host]
		"recreate":
			text = tr("Recreated %s on %s") % [file, host]
		"discard":
			text = tr("Discarded the unsent save of %s") % file if files.size() == 1 \
					else tr("Discarded %d unsent saves") % files.size()
	var panel: PanelContainer = toasts.show_success(text, Core.undo_host_copies.bind(undo) if undo >= 0 else Callable())
	if undo >= 0:
		_undos.append({"panel": panel, "undo": undo})


static func _names(files: PackedStringArray) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	var listed: int = files.size() if files.size() <= MAX_NAMES + 1 else MAX_NAMES
	for index: int in listed:
		out.append({"icon": &"TextFile", "text": files[index]})
	if listed < files.size():
		out.append({"icon": &"TextFile", "text": TranslationServer.translate("and %d more") % (files.size() - listed)})
	return out


static func _is_open(panel: Variant) -> bool:
	return is_instance_valid(panel) and not (panel as Node).is_queued_for_deletion()


func _close(key: String) -> void:
	if _is_open(_shown[key]["panel"]):
		toasts.close_toast(_shown[key]["panel"] as PanelContainer)
	_shown.erase(key)
