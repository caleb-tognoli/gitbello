extends SmokeTest
## Sign-in prompts' wiring (docs/ASKPASS.md): a repository built here in the
## fixtures folder whose `origin` is reached through a stub
## `core.sshCommand` (a POSIX sh script). The stub asks gitbello's askpass
## helper for a key's passphrase as ssh would, asks again after a wrong
## answer, then serves the fetch with `git upload-pack` on a local bare
## repository. Checks that Fetch's prompt opens the dialog (Remember on), a
## wrong answer brings the retry line, the right one lets the fetch finish,
## Cancel stops a fetch with no toast, and stopping a run closes its dialog.
## Ends with nothing remembered and no prompt open. Skipped without
## `--fixtures`, without the helper on disk (`Core.askpass_helper`) or a
## shell git can run the stub in; with them, no prompt is a failure.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const PASSPHRASE: String = "open sesame"
const STUB: String = """#!/bin/sh
# Asks for a passphrase through SSH_ASKPASS as ssh would (twice at most),
# then serves the git command against a local bare repository.
# `-V`: gitbello gives ssh its helper from OpenSSH 8.4 on.
if [ "$1" = "-V" ]; then echo "OpenSSH_9.9p1, stub" >&2; exit 0; fi
for try in 1 2; do
	answer=$("$SSH_ASKPASS" "Enter passphrase for key '/smoke/id_ed25519': ") || exit 255
	if [ "$answer" = "%s" ]; then
		case "$*" in
			*receive-pack*) exec git receive-pack '%s' ;;
			*) exec git upload-pack '%s' ;;
		esac
	fi
done
echo "git@stub.example: Permission denied (publickey)." >&2
exit 255
"""

var _repo: String = ""


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("askpass_smoke: no --fixtures, skipped")
		return
	_repo = fixtures.path_join("askpass")
	var bare: String = fixtures.path_join("askpass-remote.git")
	if not _build(bare, fixtures.path_join("askpass-ssh.sh")):
		print("askpass_smoke: git can't run a sh script here, skipped")
		return
	# No helper beside the library (a library built without it): nothing
	# can ask. With one there, a prompt that never reaches the dialog fails.
	if Core.askpass_helper().is_empty():
		print("askpass_smoke: no gitbello-askpass beside the library, skipped")
		return
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var prompts: Prompts = main.prompts()
	# Never flash the taskbar from a test.
	prompts.request_attention = func(_window: Window) -> void: pass
	var page: RepoTab = main.open_repo(_repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready() and session.can_fetch()), "the repository opened")
	var toasts: Toasts = main.toasts()
	var cancelled: Array[String] = []
	session.job_cancelled.connect(func(_job: int, label: String) -> void: cancelled.append(label))
	var fetched: Array[bool] = []
	session.job_finished.connect(func(_job: int, label: String, ok: bool, _error: Dictionary) -> void:
		if label == "fetch":
			fetched.append(ok))

	# Fetch asks for the key's passphrase in the dialog, Remember on.
	page.active_view().ops().fetch()
	if not await wait_until(func() -> bool: return prompts.dialog() != null, 15_000):
		expect(false, "a prompt reaches the dialog (helper: %s)" % Core.askpass_helper())
		await _finish(main)
		return
	var dialog: PromptDialog = prompts.dialog()
	expect_eq(String(dialog.prompt["kind"]), "passphrase", "the stub asks for a passphrase")
	expect_eq(dialog.title, "Unlock SSH key", "the dialog names what it unlocks")
	expect_eq(dialog.get_ok_button().text, "Unlock", "Unlock")
	expect((dialog.field("remember") as CheckBox).button_pressed, "Remember is on by default")
	expect(dialog.find_child("Retry", true, false) == null, "no retry line the first time")
	expect(dialog.field("secret") is LineEdit and (dialog.field("secret") as LineEdit).secret, "the field hides typing")

	# A wrong answer: the same process asks again, with the retry line.
	_answer(dialog, "wrong", false)
	expect(await wait_until(func() -> bool:
		return prompts.dialog() != null and bool(prompts.dialog().prompt["retry"])), "asked again after a wrong answer")
	dialog = prompts.dialog()
	expect(dialog.find_child("Retry", true, false) != null, "the retry line shows")
	_answer(dialog, PASSPHRASE, false)
	expect(await wait_until(func() -> bool: return fetched == [true]), "the right passphrase lets the fetch finish")
	expect(_git(["rev-parse", "--verify", "-q", "origin/main"]) != "", "it fetched main")
	expect(prompts.dialog() == null and Core.open_prompts().is_empty(), "no prompt is left open")

	# Cancel stops the fetch quietly: no error toast.
	toasts.close_all()
	page.active_view().ops().fetch()
	expect(await wait_until(func() -> bool: return prompts.dialog() != null), "the next fetch asks again (not remembered)")
	prompts.dialog().get_cancel_button().pressed.emit()
	expect(await wait_until(func() -> bool: return Core.open_prompts().is_empty() and not cancelled.is_empty()),
			"Cancel ends the fetch as cancelled")
	await get_tree().create_timer(0.3).timeout
	expect(toasts.toast_texts().is_empty(), "a cancelled prompt shows no toast: %s" % [toasts.toast_texts()])

	# Stopping the run closes its dialog.
	page.active_view().ops().fetch()
	expect(await wait_until(func() -> bool: return prompts.dialog() != null), "a third fetch asks")
	expect(session.cancel_job(int(prompts.dialog().prompt["job"])), "the fetch stops")
	expect(await wait_until(func() -> bool: return prompts.dialog() == null), "its dialog closes")
	await _finish(main)


## Leaves nothing behind for later tests: no prompt, nothing remembered.
func _finish(main: Main) -> void:
	for prompt: Dictionary in Core.open_prompts():
		Core.cancel_prompt(int(prompt["id"]))
	Core.forget_prompt_answers()
	main.queue_free()
	# The dialog lives in the root window: it goes a frame after Main.
	await get_tree().process_frame
	await get_tree().process_frame


func _answer(dialog: PromptDialog, text: String, remember: bool) -> void:
	(dialog.field("secret") as LineEdit).text = text
	(dialog.field("remember") as CheckBox).button_pressed = remember
	expect(dialog.submit(), "the answer goes")


## The repository, its bare remote and the stub ssh; false when git can't
## run a sh script here.
func _build(bare: String, stub: String) -> bool:
	if _git_in("", ["-c", "alias.probe=!sh -c 'exit 0'", "probe"]) == null:
		return false
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(["init", "-q", "-b", "main"])
	write_file(_repo.path_join("a.txt"), "a\n")
	_git(["add", "."])
	_git(["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "First"])
	_git_in("", ["clone", "-q", "--bare", _repo, bare])
	write_file(stub, STUB % [PASSPHRASE, bare, bare])
	_git(["remote", "add", "origin", "git@stub.example:repo.git"])
	_git(["config", "core.sshCommand", "sh '%s'" % stub])
	# Only host and command: an auto variant would run the stub with -G first.
	_git(["config", "ssh.variant", "simple"])
	return true


func _git(args: PackedStringArray) -> String:
	var out: Variant = _git_in(_repo, args)
	return String(out) if out != null else ""


## git's trimmed output, or null when it failed.
static func _git_in(dir: String, args: PackedStringArray) -> Variant:
	var output: Array = []
	var full: PackedStringArray = args
	if not dir.is_empty():
		full = PackedStringArray(["-C", dir]) + args
	var code: int = OS.execute("git", full, output, true)
	var text: String = String(output[0]).strip_edges() if not output.is_empty() else ""
	if code != 0:
		return null
	return text
