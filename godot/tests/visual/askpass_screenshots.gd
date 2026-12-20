extends Node
## Sign-in and passphrase prompts (docs/ASKPASS.md) in numbered shots, dark
## then light; each dialog as the window with the dialog drawn in at its
## place, and alone at 2x, with its title, subject, fields, Remember and
## buttons printed. Per theme: Unlock SSH key, the retry line after a wrong
## passphrase, an SSH password, a verification code, Trust new host, an
## unknown prompt (plain text), Sign in with username and token (github.com),
## the password alone (the URL names the user), and the toast after a
## sign-in that still fails. Dark only: the sign-in typed with Remember off
## and the eye showing the typing; then an auto-fetch that can't sign in
## (its toast) and Sync's card (drawn in), also light.
## Prompts come from real runs: `origin` is reached through a stub
## `core.sshCommand` (a sh script that asks gitbello's helper the prompt
## this script writes, then serves the fetch with `git upload-pack`), or
## over HTTP through a stub proxy here that answers every request with a
## sign-in request, for `http://github.com/…` (nothing leaves the machine).
## Builds its repositories in `--work`: an empty throwaway folder only, with
## `GITBELLO_CONFIG` and `GIT_CONFIG_GLOBAL` set to scratch files (it quits
## without the latter). Needs `gitbello-askpass` beside the library
## (`cargo xtask build`).
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const STUB: String = """#!/bin/sh
# Asks gitbello's helper (SSH_ASKPASS) the prompt in prompt.txt, as ssh
# would, up to the times in tries.txt; "ok" serves the git command.
# `-V`: gitbello gives ssh its helper from OpenSSH 8.4 on.
if [ "$1" = "-V" ]; then echo "OpenSSH_9.9p1, stub" >&2; exit 0; fi
dir='%s'
tries=$(cat "$dir/tries.txt")
n=0
while [ "$n" -lt "$tries" ]; do
	n=$((n + 1))
	answer=$("$SSH_ASKPASS" "$(cat "$dir/prompt.txt")") || exit 255
	if [ "$answer" = "ok" ] || [ "$answer" = "yes" ]; then
		exec git upload-pack '%s'
	fi
done
echo "git@stub.example: Permission denied (publickey)." >&2
exit 255
"""
const HOST_KEY: String = "The authenticity of host 'stub.example (192.0.2.7)' can't be established.\nED25519 key fingerprint is SHA256:nThbg6kXUpJWGl7E1IGOCspRomTxdCARLviKw6E5SY8.\nThis key is not known by any other names.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? "
const REPLY_401: String = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"stub\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"

var _main: Main
var _page: RepoTab
var _repo: String = ""
var _work: String = ""
var _out: String = ""
var _step: int = 0
var _ssh_url: String = "git@stub.example:app.git"
## The stub proxy: every request gets a sign-in request back.
var _server: TCPServer = TCPServer.new()
var _peers: Dictionary[StreamPeerTCP, String] = {}
var _signed: int = 0
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _process(_delta: float) -> void:
	while _server.is_listening() and _server.is_connection_available():
		_peers[_server.take_connection()] = ""
	for peer: StreamPeerTCP in _peers.keys():
		peer.poll()
		if peer.get_status() != StreamPeerTCP.STATUS_CONNECTED:
			_peers.erase(peer)
			continue
		var available: int = peer.get_available_bytes()
		if available > 0:
			_peers[peer] += peer.get_utf8_string(available)
		var request: String = _peers[peer]
		if request.contains("\r\n\r\n"):
			if request.to_lower().contains("\nauthorization: basic "):
				_signed += 1
			peer.put_data(REPLY_401.to_utf8_buffer())
			peer.disconnect_from_host()
			_peers.erase(peer)


func _run() -> void:
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--work="):
			_work = arg.trim_prefix("--work=")
	if _out.is_empty() or _work.is_empty() or OS.get_environment("GIT_CONFIG_GLOBAL").is_empty():
		printerr("askpass_screenshots: pass --work=<empty dir> --out=<dir>, with GIT_CONFIG_GLOBAL set")
		get_tree().quit(2)
		return
	var port: int = 0
	for candidate: int in range(47310, 47410):
		if _server.listen(candidate, "127.0.0.1") == OK:
			port = candidate
			break
	if port == 0:
		printerr("askpass_screenshots: no free port for the stub proxy")
		get_tree().quit(1)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_build(port)
	Core.set_settings({"auto_fetch_minutes": 0})
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1180, 720)
	_main.prompts().request_attention = func(_window: Window) -> void: pass
	Actions.run_action(&"view.theme_dark")
	_page = _main.open_repo(_repo)
	var session: RepoSession = _page.session
	await _until(func() -> bool: return session.is_ready() and session.can_fetch())
	_page.show_view(WorktreeView.View.HISTORY)

	await _kinds("")
	await _auto_fetch()
	Actions.run_action(&"view.theme_light")
	await _frames(10)
	await _kinds("-light")
	await _sync_card("-light")
	_quit()


## Every kind of prompt, the retry line and the failed sign-in's toast.
func _kinds(suffix: String) -> void:
	var light: bool = not suffix.is_empty()
	_git(["remote", "set-url", "origin", _ssh_url])
	await _ask("Enter passphrase for key '~/.ssh/id_ed25519': ", 2)
	await _shot_dialog("unlock-ssh-key" + suffix)
	_answer("wrong")
	await _until(func() -> bool: return _dialog() != null and bool(_dialog().prompt["retry"]))
	await _shot_dialog("unlock-retry" + suffix)
	await _cancel()
	await _ask("ada@stub.example's password: ")
	await _shot_dialog("ssh-password" + suffix)
	await _cancel()
	await _ask("(ada@stub.example) Verification code: ")
	await _shot_dialog("verification-code" + suffix)
	await _cancel()
	await _ask(HOST_KEY)
	await _shot_dialog("trust-new-host" + suffix)
	await _cancel()
	await _ask("Enter PIN for authenticator: ")
	await _shot_dialog("unknown-prompt" + suffix)
	await _cancel()

	# HTTPS through the stub proxy: github.com wants a token.
	_git(["remote", "set-url", "origin", "http://github.com/ada/app.git"])
	await _fetch()
	await _shot_dialog("sign-in" + suffix)
	var dialog: PromptDialog = _dialog()
	(dialog.field("user") as LineEdit).text = "ada"
	(dialog.field("secret") as LineEdit).text = "ghp_example_token"
	if not light:
		(dialog.field("remember") as CheckBox).button_pressed = false
		var eye: Button = dialog.field("secret").get_node(^"Reveal") as Button
		eye.pressed.emit()
		await _shot_dialog("sign-in-typed-remember-off-eye-on")
	var signed: int = _signed
	dialog.submit()
	await _until(func() -> bool: return _signed > signed and _main.toasts().toast_messages().size() > 0)
	await _shot("sign-in-failed-toast" + suffix)
	_main.toasts().close_all()

	# The URL names the user: the password alone.
	_git(["remote", "set-url", "origin", "http://ada@github.com/ada/app.git"])
	await _fetch()
	await _shot_dialog("password-only" + suffix)
	await _cancel()


## An auto-fetch can't sign in: it never asks, its toast says where to sign
## in, and so does Sync's card.
func _auto_fetch() -> void:
	_git(["remote", "set-url", "origin", "http://github.com/ada/app.git"])
	Core.set_settings({"auto_fetch_minutes": 1})
	await _until(func() -> bool: return _page.session.sign_in_host() != null, 90.0)
	await _until(func() -> bool: return _main.toasts().toast_messages().size() > 0)
	print("  dialog during the auto-fetch: ", _dialog() != null)
	await _shot("auto-fetch-sign-in-toast")
	_main.toasts().close_all()
	Core.set_settings({"auto_fetch_minutes": 0})
	await _sync_card("")


## Sync's card, drawn in under the button (a hover needs the OS cursor).
func _sync_card(suffix: String) -> void:
	var button: BigButton = _page.active_view().sync_button()
	var card: TooltipCard = TooltipCard.from_text(button.tooltip_text)
	var panel: PanelContainer = PanelContainer.new()
	panel.theme_type_variation = &"TooltipPanel"
	panel.add_child(card)
	# Above Main, which the root drew after this node.
	root.add_child(panel)
	await _frames(4)
	var rect: Rect2 = button.get_global_rect()
	panel.position = Vector2(clampf(rect.end.x - panel.size.x, 0.0, root.size.x - panel.size.x), rect.end.y + 4.0)
	print("  sync card: ", card.texts())
	await _shot("sync-card-sign-in" + suffix)
	panel.queue_free()
	await _frames(2)


## Writes the prompt the stub asks (`tries` times at most) and fetches.
func _ask(prompt: String, tries: int = 1) -> void:
	_write(_work.path_join("prompt.txt"), prompt)
	_write(_work.path_join("tries.txt"), str(tries))
	await _fetch()


func _fetch() -> void:
	_page.active_view().ops().fetch()
	await _until(func() -> bool: return _dialog() != null)


func _dialog() -> PromptDialog:
	return _main.prompts().dialog()


func _answer(text: String) -> void:
	var dialog: PromptDialog = _dialog()
	(dialog.field("secret") as LineEdit).text = text
	dialog.submit()


func _cancel() -> void:
	var dialog: PromptDialog = _dialog()
	if dialog != null:
		dialog.get_cancel_button().pressed.emit()
	await _until(func() -> bool: return _dialog() == null and Core.open_prompts().is_empty())
	await _frames(20)
	_main.toasts().close_all()


func _quit() -> void:
	for prompt: Dictionary in Core.open_prompts():
		Core.cancel_prompt(int(prompt["id"]))
	Core.forget_prompt_answers()
	_server.stop()
	await _frames(5)
	get_tree().quit()


func _build(port: int) -> void:
	_repo = _work.path_join("app")
	var bare: String = _work.path_join("app-remote.git")
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(["init", "-q", "-b", "main"])
	_write(_repo.path_join("README.md"), "# app\n")
	_git(["add", "."])
	_git(["-c", "user.name=Ada Lovelace", "-c", "user.email=ada@example.com", "commit", "-q", "-m", "First"])
	_git_in(_work, ["clone", "-q", "--bare", _repo, bare])
	var stub: String = _work.path_join("ssh-stub.sh")
	_write(stub, STUB % [_work, bare])
	_git(["remote", "add", "origin", _ssh_url])
	_git(["config", "core.sshCommand", "sh '%s'" % stub])
	_git(["config", "ssh.variant", "simple"])
	# HTTP goes to the stub proxy; no credential helper (Git for Windows'
	# system one would open its own window).
	_git(["config", "http.proxy", "http://127.0.0.1:%d" % port])
	_git(["config", "credential.helper", ""])


## The window with the dialog drawn in at its place, and the dialog alone
## at 2x; prints what the dialog shows.
func _shot_dialog(step: String) -> void:
	var dialog: PromptDialog = _dialog()
	if dialog == null:
		printerr("askpass_screenshots: %s: no dialog" % step)
		return
	await _frames(20)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	var own: Image = dialog.get_texture().get_image()
	own.convert(image.get_format())
	var where: Vector2i = Vector2i((Vector2(image.get_size()) - Vector2(own.get_size())) * 0.5)
	image.blit_rect(own, Rect2i(Vector2i.ZERO, own.get_size()), where)
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	var big: Image = own.duplicate() as Image
	big.resize(own.get_width() * 2, own.get_height() * 2, Image.INTERPOLATE_NEAREST)
	big.save_png(path.trim_suffix(".png") + "-2x.png")
	print("SHOT ", path, " · ", dialog.title, " · kind ", dialog.prompt["kind"], " · retry ", dialog.prompt["retry"])
	var context: Node = dialog.find_child("Context", true, false)
	print("  subject: ", _texts(dialog), " · context: ", (context as Label).text if context != null else "")
	var fields: PackedStringArray = PackedStringArray()
	for key: String in ["user", "secret", "remember"]:
		var control: Control = dialog.field(key)
		if control is LineEdit:
			fields.append("%s(secret %s)" % [key, (control as LineEdit).secret])
		elif control is CheckBox:
			fields.append("remember %s" % (control as CheckBox).button_pressed)
	print("  fields: ", fields, " · buttons: ", dialog.get_cancel_button().text, " | ", dialog.get_ok_button().text)


## The labels in the dialog, in order (the chips, the fingerprint, the
## retry line, the plain prompt).
func _texts(dialog: PromptDialog) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for node: Node in dialog.find_children("*", "Label", true, false):
		var label: Label = node as Label
		if label.is_visible_in_tree() and not label.text.is_empty():
			out.append(label.text)
	return out


func _shot(step: String) -> void:
	await _frames(20)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	print("SHOT ", path, " · toasts: ", _main.toasts().toast_texts(), " · messages: ", _main.toasts().toast_messages(),
			" · fixes: ", _main.toasts().fix_labels())


func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _git(args: PackedStringArray) -> void:
	_git_in(_repo, args)


func _git_in(dir: String, args: PackedStringArray) -> void:
	var output: Array = []
	if OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true) != 0:
		printerr("askpass_screenshots: git %s: %s" % [" ".join(args), output])


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		printerr("askpass_screenshots: timed out at shot %d" % _step)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
