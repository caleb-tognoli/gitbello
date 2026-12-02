extends SmokeTest
## Commit identity (UX.md): without a name and email the avatar button warns
## and Commit reads "Set name and email…" and opens Commit as…; Edit name and
## email… saves to the global config; the picker lists the identities in use
## in Home's repositories, ticks the current one and sets the one picked for
## this repository, picking the global one by removing the repository's own.
## The run's `GIT_AUTHOR_*` and `GIT_CONFIG_GLOBAL` are swapped for a global
## config of its own while it runs.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const IDENT_ENV: PackedStringArray = ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL",
		"GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL"]


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("commit_identity_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("identity repo")
	var work: String = fixtures.path_join("identity work")
	var global: String = fixtures.path_join("identity.gitconfig")
	# Without useConfigOnly git may guess an email from the machine's name.
	write_file(global, "[user]\n\tuseConfigOnly = true\n")
	var saved: Dictionary = {}
	for key: String in IDENT_ENV + PackedStringArray(["GIT_CONFIG_GLOBAL"]):
		saved[key] = OS.get_environment(key)
		OS.unset_environment(key)
	OS.set_environment("GIT_CONFIG_GLOBAL", global)
	_build_repo(repo, [])
	_build_repo(work, ["user.name", "Sam Lee", "user.email", "sam@work.example"])
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	Core.library_add(work)
	await _check(main, repo, work, global)
	Core.library_remove(work)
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
	expect_eq(button.text, tr("Set name and email…"), "Commit offers to set them")
	expect(not button.disabled, "and is not greyed")
	expect(Actions.is_enabled(&"changes.commit"), "Ctrl+Enter opens it too")
	expect(Actions.is_enabled(&"changes.commit_identity"), "Commit as… is in the palette")
	expect(not box.commit(), "Commit does not commit")
	var picker: IdentityPicker = box.identity_picker()
	expect(picker.visible, "it opens Commit as…")
	expect(await wait_until(func() -> bool: return picker.labels().has("Sam Lee <sam@work.example>")),
			"which lists Home's repositories' identities: %s" % ", ".join(picker.labels()))
	expect(picker.labels().has(tr("Edit name and email…")), "and Edit name and email…")
	picker.hide()

	# Edit name and email…: nobody yet, so it saves to the global config.
	box.edit_identity()
	var form: FormDialog = box.identity_form()
	expect_eq(String(form.values()["scope"]), "global", "without an identity it saves globally")
	var name_line: LineEdit = form.field("name") as LineEdit
	var email_line: LineEdit = form.field("email") as LineEdit
	expect(name_line != null and email_line != null, "the form asks for a name and an email")
	if name_line == null or email_line == null:
		return
	name_line.text = "Sam Lee"
	email_line.text = "not an address"
	form.revalidate()
	expect_eq(form.error_text(), "Enter an email address", "an email needs an @")
	email_line.text = "sam@home.example"
	form.revalidate()
	expect(form.submit(), "Save runs")
	expect(await wait_until(func() -> bool: return box.identity().get("email", "") == "sam@home.example"),
			"the box commits as the saved identity")
	expect_eq(String(box.identity().get("source", "")), "global", "set in the global config")
	expect(FileAccess.get_file_as_string(global).contains("sam@home.example"), "the global config has it")
	expect(avatar.tooltip_text.contains("sam@home.example") and avatar.tooltip_text.contains(tr("Global setting")),
			"the avatar's card says who and where: %s" % avatar.tooltip_text)
	expect(await wait_until(func() -> bool: return button.text != tr("Set name and email…")),
			"Commit is Commit again: %s" % button.text)

	# The picker: the current one ticked; another sets this repository's.
	box.open_identity()
	expect(await wait_until(func() -> bool: return picker.labels().has("✓ Sam Lee <sam@home.example>")),
			"the global identity is ticked: %s" % ", ".join(picker.labels()))
	expect(picker.choose("sam@work.example"), "the work identity is picked")
	expect(await wait_until(func() -> bool: return box.identity().get("email", "") == "sam@work.example"),
			"the box commits as the picked identity")
	expect_eq(String(box.identity().get("source", "")), "repository", "set for this repository")
	expect_eq(_git(repo, ["config", "--local", "user.email"]), "sam@work.example", "in its config")

	# Picking the global one again removes the repository's own.
	box.open_identity()
	expect(await wait_until(func() -> bool: return picker.labels().has("✓ Sam Lee <sam@work.example>")),
			"the picked identity is ticked")
	expect(picker.choose("sam@home.example"), "the global identity is picked")
	expect(await wait_until(func() -> bool: return box.identity().get("email", "") == "sam@home.example"),
			"the box commits as the global identity")
	expect_eq(String(box.identity().get("source", "")), "global", "read from the global config")
	expect_eq(_git(repo, ["config", "--local", "user.email"]), "", "the repository's own is gone")
	expect_eq(_git(work, ["config", "--local", "user.email"]), "sam@work.example", "the other repository keeps its own")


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
