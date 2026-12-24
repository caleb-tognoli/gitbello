extends SmokeTest
## Commit profiles (UX.md Commit identity) on repositories built here, with a
## global config of the run's own: a new profile with an SSH key and a
## folder (spaces and non-ASCII in its path), Save and Revert, the Save /
## Discard question before another entry, Save as profile on an identity in
## use (nothing linked), the overrides line and Use <label> with its undo,
## removing a folder, Use as global and its undo, Remove and its undo.
## `GIT_AUTHOR_*` and `GIT_CONFIG_GLOBAL` are swapped while it runs; every
## profile it saves is removed at the end.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const IDENT_ENV: PackedStringArray = ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL",
		"GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL"]
const PROFILES_JOB: String = "write commit profiles"

var _finished: Array[int] = []
var _errors: Array[String] = []


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("commit_profiles_smoke: no --fixtures, skipped")
		return
	var folder: String = fixtures.path_join("profiles wörk")
	var inside: String = folder.path_join("app")
	var repo: String = fixtures.path_join("profiles repo")
	var global: String = fixtures.path_join("profiles.gitconfig")
	var ssh: String = fixtures.path_join("profiles ssh")
	# No gpg runs: it can start daemons that outlive the test and hold its
	# output open.
	write_file(global, "[user]\n\tuseConfigOnly = true\n\tname = Sam Home\n\temail = sam@home.example\n"
			+ "[gpg]\n\tprogram = %s\n" % fixtures.path_join("no gpg here.exe").replace("\\", "/"))
	DirAccess.make_dir_recursive_absolute(ssh)
	write_file(ssh.path_join("id_work.pub"), "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIK sam@work.example\n")
	var saved: Dictionary = {}
	for key: String in IDENT_ENV + PackedStringArray(["GIT_CONFIG_GLOBAL"]):
		saved[key] = OS.get_environment(key)
		OS.unset_environment(key)
	OS.set_environment("GIT_CONFIG_GLOBAL", global)
	_build_repo(repo, [])
	_build_repo(inside, ["user.name", "Own Person", "user.email", "own@inside.example"])
	Core.set_ssh_dir(ssh)
	Core.repository_job_finished.connect(_on_finished)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	Core.library_add(inside)
	await _check(main, repo, inside, folder, global, ssh)
	await _remove_all()
	Core.library_remove(inside)
	Core.set_ssh_dir("")
	Core.repository_job_finished.disconnect(_on_finished)
	main.queue_free()
	await get_tree().process_frame
	for key: String in saved:
		if String(saved[key]).is_empty():
			OS.unset_environment(key)
		else:
			OS.set_environment(key, String(saved[key]))


func _check(main: Main, repo: String, inside: String, folder: String, global: String, ssh: String) -> void:
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.change_count() == 1), "the repository loads")
	page.show_view(WorktreeView.View.CHANGES)
	expect(Actions.is_enabled(&"changes.commit_profiles"), "Commit profiles… is enabled")
	expect(Actions.run_action(&"changes.commit_profiles"), "Commit profiles… runs")
	var dialog: CommitProfilesDialog = main.profiles_dialog()
	expect(dialog.visible, "the window opens")
	var form: ProfileForm = dialog.form()
	var undo_jobs: Array[int] = []
	dialog.undoable.connect(func(job: int, _text: String) -> void: undo_jobs.append(job))
	expect(await wait_until(func() -> bool: return dialog.lines().has("Own Person <own@inside.example> [In use]")),
			"the identities in use are listed with their badge: %s" % ", ".join(dialog.lines()))
	expect(await wait_until(func() -> bool: return dialog.lines().has("Sam Home <sam@home.example> [In use]") \
			or dialog.lines().has("* Sam Home <sam@home.example> [In use]")),
			"the global one too: %s" % ", ".join(dialog.lines()))

	# New profile: Save waits for a name and an email.
	dialog.request_select("new")
	expect_eq(dialog.selected_key(), "new", "+ shows a blank form")
	expect(form.save_button().disabled, "Save waits for the fields")
	expect_eq(form.save_button().tooltip_text, tr("Enter a name"), "and says why")
	(form.field("name") as LineEdit).text = "Sam Lee"
	(form.field("email") as LineEdit).text = "sam@work.example"
	(form.field("label") as LineEdit).text = "Work"
	(form.field("email") as LineEdit).text_changed.emit("sam@work.example")
	expect(await wait_until(func() -> bool: return bool(Core.signing_keys().get("loaded", false))), "the keys are read")
	form.set_signing("ssh")
	expect(form.key_items().has("id_work.pub · sam@work.example"), "SSH lists the public keys: %s" % ", ".join(form.key_items()))
	expect(form.key_items().has(tr("Browse…")), "and Browse…")
	form.set_ssh_key(ssh.path_join("id_work.pub"))
	form.add_folder(folder)
	expect_eq(form.folders(), PackedStringArray([folder.replace("\\", "/")]), "the folder is a chip")
	expect(not form.save_button().disabled, "Save is ready: %s" % form.save_button().tooltip_text)
	dialog.save()
	var work_row: String = "Work <sam@work.example> [1 folder, SSH]"
	expect(dialog.lines().has("* " + work_row), "the profile is saved and picked: %s" % ", ".join(dialog.lines()))
	var work: Dictionary = _profile("Work")
	expect(not work.is_empty(), "it is in the overview")
	var file: String = Core.profiles_dir().path_join("%s.gitconfig" % work.get("id", ""))
	expect(await wait_until(func() -> bool: return read_file(file).contains("sam@work.example")),
			"its git config file is written")
	expect(read_file(file).contains("id_work.pub"), "with the signing key")

	# Up/Down walk the list; Enter picks.
	var work_key: String = "profile:" + String(work["id"])
	var home_key: String = ProfileRow.row_key({"name": "Sam Home", "email": "sam@home.example"}, false)
	dialog.row(work_key).grab_focus()
	await get_tree().process_frame
	press("Down", dialog)
	await get_tree().process_frame
	expect(dialog.gui_get_focus_owner() == dialog.row(home_key),
			"Down moves to the next row: %s" % dialog.gui_get_focus_owner())
	expect_eq(dialog.selected_key(), work_key, "without picking it")
	press("Enter", dialog)
	expect_eq(dialog.selected_key(), home_key, "Enter picks it")
	# The pick rebuilds the list: Up waits for the focus to come back.
	expect(await wait_until(func() -> bool: return dialog.gui_get_focus_owner() == dialog.row(home_key)),
			"the picked row keeps the focus: %s" % dialog.gui_get_focus_owner())
	press("Up", dialog)
	expect(await wait_until(func() -> bool: return dialog.gui_get_focus_owner() == dialog.row(work_key)),
			"Up moves back: %s" % dialog.gui_get_focus_owner())
	press("Enter", dialog)
	expect_eq(dialog.selected_key(), work_key, "Up and Enter go back")

	# Edits wait for Save; Revert puts them back.
	(form.field("name") as LineEdit).text = "Sam R. Lee"
	(form.field("name") as LineEdit).text_changed.emit("Sam R. Lee")
	expect(form.is_dirty(), "an edit is unsaved")
	expect(not form.revert_button().disabled, "Revert is offered")
	expect(not read_file(file).contains("Sam R. Lee"), "nothing is written before Save")
	form.revert()
	expect_eq((form.field("name") as LineEdit).text, "Sam Lee", "Revert puts the name back")
	expect(form.save_button().disabled, "nothing to save")

	# Another entry with unsaved edits asks once, Cancel stays.
	(form.field("name") as LineEdit).text = "Sam R. Lee"
	(form.field("name") as LineEdit).text_changed.emit("Sam R. Lee")
	var own_key: String = ProfileRow.row_key({"name": "Own Person", "email": "own@inside.example"}, false)
	dialog.request_select(own_key)
	expect(dialog.leave_question() != null, "Save / Discard is asked")
	if dialog.leave_question() != null:
		expect_eq(dialog.leave_question().button_texts(), PackedStringArray(["Discard", "Cancel", "Save"]),
				"the question has the app's button order")
		expect_eq(dialog.leave_question().alternative_button().theme_type_variation, &"DangerButton",
				"Discard is red")
	dialog.request_select(own_key)
	expect(dialog.leave_question() != null and dialog.selected_key() == "profile:" + String(work["id"]),
			"a second move does not ask twice")
	dialog.answer("cancel")
	expect_eq((form.field("name") as LineEdit).text, "Sam R. Lee", "Cancel keeps the edit")
	dialog.request_select(own_key)
	dialog.answer("discard")
	expect_eq(dialog.selected_key(), own_key, "Discard moves on")
	expect(not read_file(file).contains("Sam R. Lee"), "the edit was dropped")

	# An identity in use saved as a profile: nothing is linked.
	expect_eq(form.mode, "use", "an identity in use opens as a new profile")
	expect_eq(form.save_button().text, tr("Save as profile"), "its button")
	expect_eq((form.field("label") as LineEdit).placeholder_text, "inside.example", "the label falls back to the domain")
	dialog.save()
	expect(not _profile("inside.example").is_empty(), "it is saved with the domain as label: %s" % ", ".join(dialog.lines()))
	expect(await wait_until(func() -> bool: return _finished.size() >= 2), "the saves finish")
	expect_eq(_git(inside, ["config", "--local", "user.email"]), "own@inside.example", "the repository keeps its own")
	expect_eq(_git(inside, ["config", "--local", "--get-all", "include.path"]), "", "nothing is linked")

	# The folder's repository commits as someone else: Use Work clears it.
	dialog.request_select("profile:" + String(work["id"]))
	Core.load_identities()
	expect(await wait_until(func() -> bool: return not form.overrides_text().is_empty()),
			"the overrides line shows")
	expect(form.overrides_text().contains(folder.get_file()), "naming the folder: %s" % form.overrides_text())
	dialog.use_here()
	expect(await wait_until(func() -> bool: return _git(inside, ["config", "--local", "user.email"]).is_empty()),
			"Use Work removes the repository's own identity")
	expect_eq(_git(inside, ["var", "GIT_AUTHOR_IDENT"]).get_slice(">", 0).get_slice("<", 1), "sam@work.example",
			"so the folder rule applies")
	expect(await wait_until(func() -> bool: return main.toasts().toast_texts().has(
			tr("Repositories under its folders commit as %s") % "Work")), "an Undo toast: %s" % ", ".join(main.toasts().toast_texts()))
	expect_eq(Core.undo_profiles(undo_jobs.back()) >= 0, true, "Undo runs")
	expect(await wait_until(func() -> bool: return _git(inside, ["config", "--local", "user.email"]) == "own@inside.example"),
			"Undo puts its identity back")

	# A folder removed is saved like any edit.
	form.remove_folder(0)
	expect(form.is_dirty(), "removing the folder is an edit")
	dialog.save()
	expect(dialog.lines().has("* Work <sam@work.example> [SSH]"), "the badge goes: %s" % ", ".join(dialog.lines()))

	# Use as global: asked first, the global config's own identity goes.
	dialog.confirm_global()
	var ask: FormDialog = dialog.confirmation()
	expect(ask != null, "Use as global asks first")
	if ask == null:
		return
	expect(ask.item_texts().has("Sam Home <sam@home.example>"), "naming what leaves the global config: %s"
			% ", ".join(ask.item_texts()))
	expect(ask.submit(), "it is confirmed")
	expect(dialog.lines().has("* Work <sam@work.example> [Global, SSH]"),
			"Work is Global at once: %s" % ", ".join(dialog.lines()))
	expect(dialog.row(home_key) == null, "and the old global identity is gone")
	expect(await wait_until(func() -> bool: return not read_file(global).contains("sam@home.example")),
			"the global config's own email goes: %s" % ", ".join(_errors))
	expect(await wait_until(func() -> bool: return String(session.commit_identity().get("email", "")) == "sam@work.example"),
			"the repository commits as Work: %s" % session.commit_identity())
	expect(form.menu_labels().has(tr("Use as global") + " (disabled)"), "and can't be made global again")
	expect(await wait_until(func() -> bool: return not undo_jobs.is_empty() and Core.can_undo_profiles(undo_jobs.back())),
			"it can be undone")
	Core.undo_profiles(undo_jobs.back())
	expect(await wait_until(func() -> bool: return read_file(global).contains("sam@home.example")),
			"Undo puts the global identity back")
	expect(await wait_until(func() -> bool: return dialog.lines().has("* Work <sam@work.example> [SSH]") \
			and dialog.row(home_key) != null), "the window follows Undo: %s" % ", ".join(dialog.lines()))
	expect(await wait_until(func() -> bool: return String(session.commit_identity().get("email", "")) == "sam@home.example"),
			"the repository commits as before")

	# Remove: asked first, naming what is set to it; Undo brings it back.
	dialog.request_select("profile:" + String(work["id"]))
	dialog.confirm_remove()
	ask = dialog.confirmation()
	expect(ask != null and ask.item_texts().has("Work"), "Remove asks first")
	if ask == null:
		return
	expect(ask.submit(), "it is confirmed")
	expect(not dialog.lines().has("Work <sam@work.example> [SSH]") and _profile("Work").is_empty(),
			"Work is gone: %s" % ", ".join(dialog.lines()))
	expect(await wait_until(func() -> bool: return not FileAccess.file_exists(file)), "its file goes")
	expect(await wait_until(func() -> bool: return Core.can_undo_profiles(undo_jobs.back())), "it can be undone")
	Core.undo_profiles(undo_jobs.back())
	expect(await wait_until(func() -> bool: return not _profile("Work").is_empty() and FileAccess.file_exists(file)),
			"Undo brings it and its file back")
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


func _on_finished(job: int, _path: String, label: String, ok: bool, error: Dictionary) -> void:
	if label == PROFILES_JOB:
		_finished.append(job)
		if not ok:
			_errors.append("job %d: %s" % [job, error])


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
