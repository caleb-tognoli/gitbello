extends SmokeTest
## Commit identity (UX.md): without a name and email the avatar button warns
## and Commit reads "Set name and email…" and opens Commit as…, which lists
## the identities in use in Home's repositories, then Commit profiles…. In
## the window, the first profile saved with no global identity becomes it
## (with an Undo toast); a later one is only saved. The picker ticks who commits now, sets an identity in use for this
## repository, links a profile, and picking the global one removes the
## repository's own. The run's `GIT_AUTHOR_*` and `GIT_CONFIG_GLOBAL` are
## swapped for a global config of its own while it runs; its profiles are
## removed at the end.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const IDENT_ENV: PackedStringArray = ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL",
		"GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL"]
const PROFILES_JOB: String = "write commit profiles"

var _finished: Array[int] = []


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("commit_identity_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("identity repo")
	var work: String = fixtures.path_join("identity work")
	var global: String = fixtures.path_join("identity.gitconfig")
	# Without useConfigOnly git may guess an email from the machine's name. No
	# gpg runs: it can start daemons that outlive the test and hold its output.
	write_file(global, "[user]\n\tuseConfigOnly = true\n"
			+ "[gpg]\n\tprogram = %s\n" % fixtures.path_join("no gpg here.exe").replace("\\", "/"))
	var saved: Dictionary = {}
	for key: String in IDENT_ENV + PackedStringArray(["GIT_CONFIG_GLOBAL"]):
		saved[key] = OS.get_environment(key)
		OS.unset_environment(key)
	OS.set_environment("GIT_CONFIG_GLOBAL", global)
	_build_repo(repo, [])
	_build_repo(work, ["user.name", "Sam Lee", "user.email", "sam@work.example"])
	Core.repository_job_finished.connect(_on_finished)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	Core.library_add(work)
	await _check(main, repo, work, global)
	await _remove_all()
	Core.library_remove(work)
	Core.repository_job_finished.disconnect(_on_finished)
	main.queue_free()
	await get_tree().process_frame
	for key: String in saved:
		if String(saved[key]).is_empty():
			OS.unset_environment(key)
		else:
			OS.set_environment(key, String(saved[key]))


func _check(main: Main, repo: String, work: String, global: String) -> void:
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.change_count() == 1), "the repository loads")
	page.show_view(WorktreeView.View.CHANGES)
	var box: CommitBox = page.changes().commit_box()
	var button: Button = box.find_child("CommitButton", true, false) as Button
	var avatar: Button = box.find_child("IdentityButton", true, false) as Button
	var summary: LineEdit = box.find_child("Summary", true, false) as LineEdit
	expect(avatar != null and summary.is_ancestor_of(avatar), "the avatar button sits in the summary")
	if avatar == null:
		return

	# Nobody: a warning, and Commit becomes the fix.
	expect(await wait_until(func() -> bool: return bool(box.identity().get("missing", false))),
			"git has no name and email here")
	box.set_message("Fix login", "")
	await get_tree().process_frame
	expect(avatar.visible and avatar.icon != null, "the avatar button shows a warning")
	expect(await wait_until(func() -> bool: return button.text == tr("Set name and email…")),
			"Commit offers to set them: %s" % button.text)
	expect(not button.disabled, "and is not greyed")
	expect(Actions.is_enabled(&"changes.commit"), "Ctrl+Enter opens it too")
	expect(Actions.is_enabled(&"changes.commit_identity"), "Commit as… is in the palette")
	expect(not box.commit(), "Commit does not commit")
	var picker: IdentityPicker = box.identity_picker()
	expect(picker.visible, "it opens Commit as…")
	expect(await wait_until(func() -> bool: return picker.labels().has("Sam Lee <sam@work.example>")),
			"which lists Home's repositories' identities: %s" % ", ".join(picker.labels()))
	var all_label: String = Actions.get_action(&"changes.commit_profiles").label
	expect(picker.labels().has(all_label) and not picker.labels().has(tr("New profile…")),
			"then Commit profiles… alone: %s" % ", ".join(picker.labels()))

	# The first profile saved with nobody global becomes the global identity.
	var dialog: CommitProfilesDialog = main.profiles_dialog()
	(picker.find_child("CommitProfiles", true, false) as Button).pressed.emit()
	expect(not picker.visible and dialog.visible, "Commit profiles… closes the picker and opens the window")
	expect(dialog.lines().has("* Sam Lee <sam@work.example> [%s]" % tr("In use")),
			"on the first entry, an identity in use with its badge: %s" % ", ".join(dialog.lines()))
	dialog.request_select("new")
	expect_eq(dialog.selected_key(), "new", "+ opens a blank form")
	var form: ProfileForm = dialog.form()
	(form.field("name") as LineEdit).text = "Sam Lee"
	(form.field("email") as LineEdit).text = "sam@home.example"
	(form.field("email") as LineEdit).text_changed.emit("sam@home.example")
	expect_eq(form.block_reason(), "", "the label falls back to the domain")
	dialog.save()
	expect(await wait_until(func() -> bool: return box.identity().get("email", "") == "sam@home.example"),
			"the box commits as the new profile: %s" % box.identity())
	expect_eq(String(session.commit_profile().get("how", "")), "global", "the profile is the global identity")
	expect(read_file(global).contains("include"), "the global config includes gitbello's profiles")
	expect(avatar.tooltip_text.contains("home.example · " + tr("Global setting")),
			"the avatar's card names the profile: %s" % avatar.tooltip_text)
	expect(await wait_until(func() -> bool: return main.toasts().toast_texts().has(
			tr("%s is the global identity") % "home.example")), "with an Undo toast: %s" % ", ".join(main.toasts().toast_texts()))
	expect(await wait_until(func() -> bool: return button.text != tr("Set name and email…")),
			"Commit is Commit again: %s" % button.text)
	# A second profile saved in the same window stays a plain profile.
	dialog.request_select("new")
	(form.field("label") as LineEdit).text = "Second"
	(form.field("name") as LineEdit).text = "Sam Lee"
	(form.field("email") as LineEdit).text = "sam@second.example"
	(form.field("email") as LineEdit).text_changed.emit("sam@second.example")
	dialog.save()
	expect(await wait_until(func() -> bool: return not _profile("Second").is_empty()), "a second profile is saved")
	await get_tree().create_timer(0.5).timeout
	expect(not bool(_profile("Second").get("global", false)) and bool(_profile("home.example").get("global", false)),
			"the first one stays the global identity")
	expect_eq(String(box.identity().get("email", "")), "sam@home.example", "and the box still commits as it")
	dialog.hide()

	# The picker: the profile ticked; an identity in use is set here.
	box.open_identity()
	expect(await wait_until(func() -> bool: return picker.labels().has("✓ home.example <sam@home.example>")),
			"the global profile is ticked: %s" % ", ".join(picker.labels()))
	expect(picker.choose("sam@work.example"), "the work identity is picked")
	expect(await wait_until(func() -> bool: return box.identity().get("email", "") == "sam@work.example"),
			"the box commits as the picked identity")
	expect_eq(String(box.identity().get("source", "")), "repository", "set for this repository")
	expect_eq(_git(repo, ["config", "--local", "user.email"]), "sam@work.example", "in its config")

	# A profile picked is linked here, in place of the repository's own.
	box.open_identity()
	expect(await wait_until(func() -> bool: return picker.labels().has("✓ Sam Lee <sam@work.example>")),
			"the picked identity is ticked: %s" % ", ".join(picker.labels()))
	expect(picker.choose_profile("home.example"), "the profile is picked")
	expect(await wait_until(func() -> bool: return String(session.commit_profile().get("how", "")) == "repository"),
			"the profile is linked here: %s" % session.commit_profile())
	expect(await wait_until(func() -> bool: return box.identity().get("email", "") == "sam@home.example"),
			"the box commits as it")
	expect_eq(_git(repo, ["config", "--local", "user.email"]), "", "the repository's own is gone")
	expect_eq(_git(work, ["config", "--local", "user.email"]), "sam@work.example", "the other repository keeps its own")

	# A profile saved with a global identity is only saved; picked, it is
	# linked here.
	Actions.run_action(&"changes.commit_profiles")
	dialog.request_select("new")
	expect(dialog.visible and dialog.selected_key() == "new", "a blank form")
	(form.field("label") as LineEdit).text = "Client"
	(form.field("name") as LineEdit).text = "Sam Lee"
	(form.field("email") as LineEdit).text = "sam@client.example"
	(form.field("email") as LineEdit).text_changed.emit("sam@client.example")
	var toasts: int = main.toasts().toast_texts().size()
	dialog.save()
	expect(await wait_until(func() -> bool: return not _profile("Client").is_empty()), "the profile is saved")
	await get_tree().create_timer(0.3).timeout
	expect(bool(_profile("home.example").get("global", false)) and not bool(_profile("Client").get("global", false)),
			"the global identity stays")
	expect_eq(String(session.commit_profile().get("label", "")), "home.example", "nothing is linked here")
	expect(main.toasts().toast_texts().size() <= toasts, "no toast: %s" % ", ".join(main.toasts().toast_texts()))
	dialog.hide()
	box.open_identity()
	expect(await wait_until(func() -> bool: return picker.labels().has("Client <sam@client.example>")),
			"the picker lists it: %s" % ", ".join(picker.labels()))
	expect(picker.choose_profile("Client"), "the profile is picked")
	expect(await wait_until(func() -> bool: return session.commit_profile().get("label", "") == "Client"),
			"it is linked here: %s (toasts: %s)" % [session.commit_profile(), ", ".join(main.toasts().toast_texts())])
	expect(await wait_until(func() -> bool: return box.identity().get("email", "") == "sam@client.example"),
			"the box commits as it")

	# Commit profiles… opens the window.
	box.open_identity()
	(picker.find_child("CommitProfiles", true, false) as Button).pressed.emit()
	expect(not picker.visible and dialog.visible, "Commit profiles… opens the window")
	# The count badge comes with the overview the link reloads.
	expect(await wait_until(func() -> bool: return dialog.lines().has("* Client <sam@client.example> [1 repository]")),
			"on the profile in use here, linked once: %s" % ", ".join(dialog.lines()))
	dialog.hide()


func _profile(label: String) -> Dictionary:
	for value: Variant in Core.profiles_overview().get("profiles", []) as Array:
		if String((value as Dictionary)["label"]) == label:
			return value as Dictionary
	return {}


## Removes every saved profile and waits for the writes.
func _remove_all() -> void:
	for value: Variant in Core.profiles_overview().get("profiles", []) as Array:
		var job: int = Core.remove_profile(String((value as Dictionary)["id"]))
		await wait_until(func() -> bool: return _finished.has(job))


func _on_finished(job: int, _path: String, label: String, _ok: bool, _error: Dictionary) -> void:
	if label == PROFILES_JOB:
		_finished.append(job)


func _build_repo(repo: String, config: Array) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	for i: int in range(0, config.size(), 2):
		_git(repo, ["config", String(config[i]), String(config[i + 1])])
	write_file(repo.path_join("a.txt"), "a\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Base", "-c", "user.email=base@example.com", "commit", "-q", "-m", "base"])
	write_file(repo.path_join("a.txt"), "a2\n")


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
