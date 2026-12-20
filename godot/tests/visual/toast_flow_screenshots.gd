extends Node
## Drives the toast rules through the real app and saves one screenshot per
## step: a commit (no toast), a discard (Undo toast), Copy hash, a fetch from
## the palette (progress), a rejected push with its pull-then-push fixes and
## Details, remote failures (a host that does not resolve with Try again, a
## refused SSH key with Open terminal, a missing repository with Change
## URL…, then the unreachable host light), the light theme,
## a burst in a small window, two discards whose Undo toasts close as Edit →
## Undo takes each back, and a long fetch ending in the background (it logs
## the attention request instead of flashing the taskbar). Commits, discards
## and fetches in `--repo`:
## a throwaway CLI fixture with a remote (`repo-8`) only, with
## `GITBELLO_CONFIG` set to a scratch file.
## `-- --repo=<fixture repo> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _main: Main
var _out: String = ""
var _step: int = 0
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	_run.call_deferred()


func _run() -> void:
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
	if _out.is_empty() or repo.is_empty():
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 800)
	Input.warp_mouse(Vector2(4, 4))
	Actions.run_action(&"view.theme_dark")
	var page: RepoTab = _main.open_repo(repo)
	await _until(func() -> bool: return page.session.is_ready())
	page.show_view(WorktreeView.View.CHANGES)
	var session: RepoSession = page.session
	var toasts: Toasts = _main.toasts()
	var view: ChangesView = page.changes()

	# A commit: the list empties and the undo strip shows it; no toast.
	_write(repo.path_join("toast-demo.txt"), "first\n")
	await _until(func() -> bool: return view.commit_box().can_commit() or _has_change(session))
	view.commit_box().set_message("Add the toast demo", "")
	await _until(func() -> bool: return view.commit_box().can_commit())
	view.commit_box().commit()
	await _until(func() -> bool: return not session.undoable_commit().is_empty() and not _has_change(session))
	await _shot("commit-no-toast", "no toast after a commit: %d" % toasts.toast_count())

	# A discard: the toast offers Undo, with its time-left line.
	_write(repo.path_join("toast-demo.txt"), "first\nsecond\n")
	await _until(func() -> bool: return _has_change(session))
	view._discard_paths(PackedStringArray(["toast-demo.txt"]))
	view.discard_form().submit()
	await _until(func() -> bool: return toasts.fix_labels().has("Undo"))
	await _wait(1.0)
	await _shot("discard-undo-toast", "toasts: %s" % [toasts.toast_texts()])

	# Copy hash: nothing else shows it.
	page.ops().copy_hash(String(session.undoable_commit()["oid"]))
	await _shot("copy-hash-toast", "toasts: %s" % [toasts.toast_texts()])
	_clear(toasts)

	# A fetch from the palette: no button behind it, so a progress toast.
	page.ops().fetch()
	await _frames(2)
	await _shot("fetch-progress-toast", "toasts: %s" % [toasts.toast_texts()])
	await _until(func() -> bool: return toasts.toast_count() == 0)
	await _shot("fetch-done-no-toast", "toasts after the fetch: %d" % toasts.toast_count())

	# A rejected push (the remote has a commit main lacks): its fixes pull,
	# then push again.
	page.ops().push()
	await _until(func() -> bool: return toasts.fix_labels().has("Pull and rebase"))
	await _shot("error-toast", "toasts: %s, fixes: %s" % [toasts.toast_texts(), toasts.fix_labels()])
	_clear(toasts)

	# Remote failures, each with its fix.
	var url: String = _git(repo, ["remote", "get-url", "origin"])
	_git(repo, ["remote", "set-url", "origin", "https://gitbello.invalid/team/app.git"])
	page.ops().fetch()
	await _until(func() -> bool: return toasts.fix_labels().has("Try again"))
	await _shot("unreachable-toast", "toasts: %s / %s, fixes: %s, Sync card: %s" % [toasts.toast_texts(),
			toasts.toast_messages(), toasts.fix_labels(), page.active_view().sync_button().tooltip_text])
	_clear(toasts)
	var stub: String = OS.get_temp_dir().path_join("gitbello-ssh-refused.sh")
	_write(stub, "echo 'git@gitbello.test: Permission denied (publickey).' >&2\nexit 255\n")
	_git(repo, ["config", "core.sshCommand", "sh '%s'" % stub])
	_git(repo, ["remote", "set-url", "origin", "git@gitbello.test:team/app.git"])
	page.ops().fetch()
	await _until(func() -> bool: return toasts.fix_labels().has("Open terminal"))
	await _shot("auth-failed-toast", "toasts: %s / %s, fixes: %s" % [toasts.toast_texts(),
			toasts.toast_messages(), toasts.fix_labels()])
	_clear(toasts)
	_git(repo, ["config", "--unset", "core.sshCommand"])
	_git(repo, ["remote", "set-url", "origin", "../moved-away.git"])
	page.ops().fetch()
	await _until(func() -> bool: return toasts.fix_labels().has("Change URL…"))
	await _shot("not-found-toast", "toasts: %s / %s, fixes: %s" % [toasts.toast_texts(),
			toasts.toast_messages(), toasts.fix_labels()])
	_clear(toasts)
	Actions.run_action(&"view.theme_light")
	_git(repo, ["remote", "set-url", "origin", "https://gitbello.invalid/team/app.git"])
	# A push this time: the same fetch toast would be a repeat.
	page.ops().push()
	await _until(func() -> bool: return toasts.fix_labels().has("Try again"))
	await _shot("unreachable-toast-light", "toasts: %s / %s" % [toasts.toast_texts(), toasts.toast_messages()])
	_clear(toasts)
	Actions.run_action(&"view.theme_dark")
	_git(repo, ["remote", "set-url", "origin", url])
	page.ops().fetch()
	await _until(func() -> bool: return not page.active_view().sync_button().tooltip_text.contains("Can't reach"))
	await _until(func() -> bool: return toasts.toast_count() == 0)
	print("SYNC CARD after reaching the remote: %s" % page.active_view().sync_button().tooltip_text)
	Core.git_error.emit(repo, {"kind": "non_fast_forward", "title": "Push rejected",
		"message": "The remote has commits this branch does not have. Pull them, then push again.",
		"command": "push --progress origin refs/heads/main:refs/heads/main",
		"stderr": "! [rejected] main -> main (fetch first)"})

	# The same in the light theme, with a success below the error.
	Actions.run_action(&"view.theme_light")
	page.ops().copy_hash(String(session.undoable_commit()["oid"]))
	await _shot("light-theme", "toasts: %s" % [toasts.toast_texts()])

	# A burst in a small window: bounded, scrolling, with the count.
	Actions.run_action(&"view.theme_dark")
	root.size = Vector2i(960, 600)
	for i: int in 5:
		toasts.show_toast("repo-%d: Cannot update worktree" % (i + 3),
				"Local changes would be overwritten. Commit or shelve the changes before switching branches.")
	await _shot("burst-small-window", "toasts: %d" % toasts.toast_count())
	_clear(toasts)
	root.size = Vector2i(1280, 800)

	# Two discards, two Undo toasts; Edit → Undo closes the one it takes back.
	var before: int = session.change_count()
	_write(repo.path_join("toast-demo.txt"), "first\nedited\n")
	_write(repo.path_join("toast-new.txt"), "new\n")
	await _until(func() -> bool: return session.change_count() == before + 2)
	view._discard_paths(PackedStringArray(["toast-demo.txt"]))
	view.discard_form().submit()
	await _until(func() -> bool: return toasts.fix_labels().size() == 1 and session.change_count() == before + 1)
	view._discard_paths(PackedStringArray(["toast-new.txt"]))
	view.discard_form().submit()
	await _until(func() -> bool: return toasts.fix_labels().size() == 2 and session.change_count() == before)
	await _wait(0.5)
	await _shot("two-undo-toasts", "toasts: %s, Edit → Undo: %s" % [toasts.toast_texts(),
			Actions.get_action(&"edit.undo").menu_label])
	Actions.run_action(&"edit.undo")
	await _until(func() -> bool: return toasts.fix_labels().size() == 1 and session.change_count() == before + 1)
	await _shot("edit-undo-closes-its-toast", "toasts: %s, changes: %d" % [toasts.toast_texts(), session.change_count()])
	Actions.run_action(&"edit.undo")
	await _until(func() -> bool: return toasts.toast_count() == 0 and session.change_count() == before + 2)
	await _shot("edit-undo-closes-the-other", "toasts: %d, changes: %d" % [toasts.toast_count(), session.change_count()])

	# A fetch that ends while the app is in the background asks for attention
	# (threshold lowered: a fixture fetch is quick).
	var asked: Array[int] = [0]
	toasts.request_attention = func() -> void: asked[0] += 1
	toasts.attention_msec = 0
	toasts.notification(NOTIFICATION_APPLICATION_FOCUS_OUT)
	page.ops().fetch()
	await _frames(2)
	await _until(func() -> bool: return toasts.toast_count() == 0)
	await _shot("fetch-in-background", "attention requested %d time(s)" % asked[0])
	toasts.notification(NOTIFICATION_APPLICATION_FOCUS_IN)
	page.ops().fetch()
	await _frames(2)
	await _until(func() -> bool: return toasts.toast_count() == 0)
	print("ATTENTION after a focused fetch: %d" % asked[0])
	get_tree().quit(0)


## Runs git in `repo` and returns its trimmed output.
func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	var full: PackedStringArray = PackedStringArray(["-C", repo])
	full.append_array(args)
	OS.execute("git", full, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


func _has_change(session: RepoSession) -> bool:
	return session.change_count() > 0


func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _clear(toasts: Toasts) -> void:
	for panel: Node in toasts.get_node("Scroll/Stack").get_children():
		panel.queue_free()


func _shot(step: String, note: String) -> void:
	await _frames(12)
	_main.queue_redraw()
	await RenderingServer.frame_post_draw
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	root.get_texture().get_image().save_png(path)
	print("SHOT ", path, " · ", note)


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


func _wait(seconds: float) -> void:
	await get_tree().create_timer(seconds).timeout
