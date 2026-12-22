extends Node
## The commit box in numbered shots per theme, each with a 2x crop of the
## box: the summary's character count (under 50 characters: no count, 59:
## muted, 88: warning, and unfocused), the commit button's ▾ menu (opening
## above it) with files ticked, then with nothing ticked and Sign off on,
## and amend mode started from Changes; then the box filled from
## `commit.template` in both themes and a pre-commit hook's rejection with
## Commit anyway in both;
## then who commits, each in both themes: no name and email (the warning and
## Set name and email…) and Commit as… then (a Home repository's identity,
## Commit profiles…); after the window's first profile became the global one
## and a second was saved, the avatar's card naming it (drawn in) and Commit
## as… with the profiles; a profile linked here and its card; then a commit whose
## signing fails with Commit unsigned.
## Pass --repo=<CLI fixture repo-1> --out=<directory> and set GITBELLO_CONFIG
## and GIT_CONFIG_GLOBAL to scratch files before launching windowed (it quits
## without the latter and writes identities into it). It sets
## `commit.template`, a rejecting pre-commit hook and a bogus signing key for
## the run, then removes them, adds a repository beside the fixture to Home
## and saves two commit profiles (removed at the end); nothing is committed
## (throwaway fixtures only).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const TEMPLATE: String = "# Summary: TICKET-<n> what changed\nTICKET-\n\n# Why it changed\nWhy:\n\nRefs:\n"
const SUMMARIES: Array[Array] = [
	["under-50", "Fix the stash order after a rename"],
	["59-muted", "Keep the stash order when a branch is renamed in a worktree"],
	["88-warning", "Keep the stash order when a branch is renamed in another worktree of the same repository"],
]
const IDENT_ENV: PackedStringArray = ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL",
		"GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL"]

var _out: String = ""
var _step: int = 1


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty() or OS.get_environment("GIT_CONFIG_GLOBAL").is_empty():
		printerr("commit_box_screenshots: pass --repo=<fixture> --out=<directory> and set GIT_CONFIG_GLOBAL")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	# Someone to commit as until the identity shots take it away.
	for key: String in IDENT_ENV:
		OS.set_environment(key, "fixture@example.com" if key.ends_with("EMAIL") else "Fixture")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.change_count() >= 1):
		return
	page.show_view(WorktreeView.View.CHANGES)
	var box: CommitBox = page.changes().commit_box()
	var template_path: String = OS.get_cache_dir().path_join("gitbello-shot-template.txt")
	var file: FileAccess = FileAccess.open(template_path, FileAccess.WRITE)
	file.store_string(TEMPLATE)
	file.close()
	_git(repo, ["config", "commit.template", template_path])
	var hook_path: String = repo.path_join(".git/hooks/pre-commit")
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		for entry: Array in SUMMARIES:
			box.set_message(String(entry[1]), "")
			box.focus_summary()
			await _shot("%s-%s" % [entry[0], theme], box)
		get_viewport().gui_release_focus()
		await _shot("88-warning-unfocused-" + theme, box)
		# The commit button's ▾, opening above it: files ticked (Commit empty
		# greyed), then nothing ticked with Sign off on (the button greyed).
		box.set_message(String(SUMMARIES[0][1]), "")
		await _menu_shot("more-menu-" + theme, box)
		session.pick_all(false)
		Actions.run_action(&"changes.sign_off")
		box.set_message("Run CI again", "")
		if not await _wait(func() -> bool: return box.can_commit_empty() and not box.can_commit()):
			return
		await _menu_shot("more-menu-nothing-ticked-" + theme, box)
		print("SIGN OFF tooltip=%s" % (box.get_node("%CommitButton") as Button).tooltip_text.c_escape())
		Actions.run_action(&"changes.sign_off")
		session.pick_all(true)
		# Amend started from Changes.
		if not await _wait(func() -> bool: return Actions.is_enabled(&"commit.amend")):
			return
		Actions.run_action(&"commit.amend")
		if not await _wait(func() -> bool: return box.is_amend() and box.can_commit()):
			return
		await _shot("amend-from-changes-" + theme, box)
		box.cancel_amend()
	# Both template shots before the hook's: a rejected commit's output stays
	# in the box until the next attempt.
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		box.set_message("", "")
		session.load_commit_template()
		if not await _wait(func() -> bool: return box.summary() == "TICKET-"):
			return
		print("TEMPLATE summary=%s body=%s reason=%s" % [box.summary(), box.body().c_escape(), box.block_reason()])
		await _shot("template-" + theme, box)
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		file = FileAccess.open(hook_path, FileAccess.WRITE)
		file.store_string("#!/bin/sh\necho 'lint: src/login.rs:12: unused variable `token`' >&2\nexit 1\n")
		file.close()
		box.set_message("TICKET-12 Fix login", "Why: the session expired")
		box.commit()
		if not await _wait(func() -> bool: return not box.is_busy() and box.can_commit_anyway()):
			return
		print("HOOK output=%s anyway=%s" % [box.output_text(), box.can_commit_anyway()])
		await _shot("hook-rejected-" + theme, box)
		DirAccess.remove_absolute(hook_path)
	_git(repo, ["config", "--unset", "commit.template"])
	DirAccess.remove_absolute(template_path)
	box.set_message("", "")
	box.save_draft()
	if not await _identity_shots(main, repo):
		return
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## The ▾'s menu drawn in above the commit button, its items printed.
func _menu_shot(shot_name: String, box: CommitBox) -> void:
	box.open_more_menu()
	var menu: ActionMenu = box.more_menu()
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var more: Rect2 = box.more_button().get_global_rect()
	var menu_at: Vector2i = Vector2i(Vector2(more.end.x, more.position.y) * scale) - menu.size
	print("MORE %s sign_off=%s" % [menu.labels(true), Actions.get_action(&"changes.sign_off").is_checked()])
	await _shot(shot_name, box, menu, Rect2i(menu_at, menu.size))
	menu.hide()


## Who commits: nobody and Commit as… then; the first profile saved in the
## window (global, so the card names it), the picker with profiles, a profile linked
## here and its card; then Commit unsigned after signing fails.
func _identity_shots(main: Main, repo: String) -> bool:
	for key: String in IDENT_ENV:
		OS.unset_environment(key)
	var global: String = OS.get_environment("GIT_CONFIG_GLOBAL")
	var file: FileAccess = FileAccess.open(global, FileAccess.WRITE)
	# Without useConfigOnly git may guess an email from the machine's name;
	# a missing gpg makes signing fail without starting gpg's daemons.
	var no_gpg: String = repo.get_base_dir().path_join("no gpg here.exe").replace("\\", "/")
	file.store_string("[user]\n\tuseConfigOnly = true\n[gpg]\n\tprogram = %s\n" % no_gpg)
	file.close()
	var work: String = repo.get_base_dir().path_join("identity-work")
	DirAccess.make_dir_recursive_absolute(work)
	_git(work, ["init", "-q", "-b", "main"])
	_git(work, ["config", "user.name", "Sam Lee"])
	_git(work, ["config", "user.email", "sam@work.example"])
	Core.library_add(work)
	# Opened again, so the identity is read without the environment's.
	while main.tab_count() > 0:
		main.close_tab(0)
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready()):
		return false
	page.show_view(WorktreeView.View.CHANGES)
	var box: CommitBox = page.changes().commit_box()
	if not await _wait(func() -> bool: return bool(box.identity().get("missing", false))):
		return false
	box.set_message("Fix login", "")
	var picker: IdentityPicker = box.identity_picker()
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		print("IDENTITY %s reason=%s" % [box.identity(), session.commit_block_reason(false)])
		await _shot("no-identity-" + theme, box)
		box.open_identity()
		if not await _wait(func() -> bool: return picker.labels().has("Sam Lee <sam@work.example>")):
			return false
		print("PICKER %s" % [picker.labels()])
		await _shot("commit-as-nobody-" + theme, box, picker, _above_summary(box, picker))
		picker.hide()

	# Commit profiles… from Commit as…: with nobody global, the first profile
	# saved becomes global.
	var dialog: CommitProfilesDialog = main.profiles_dialog()
	box.open_identity()
	(picker.find_child("CommitProfiles", true, false) as Button).pressed.emit()
	dialog.request_select("new")
	var form: ProfileForm = dialog.form()
	_fill(form, "Personal", "Sam Lee", "sam@home.example")
	dialog.save()
	if not await _wait(func() -> bool: return box.identity().get("email", "") == "sam@home.example"):
		return false
	dialog.request_select("new")
	_fill(form, "Work", "Sam Lee", "sam.lee@company.example")
	dialog.save()
	if not await _wait(func() -> bool: return Core.profiles_overview().get("profiles", []).size() == 2):
		return false
	dialog.hide()
	var avatar: Button = box.find_child("IdentityButton", true, false) as Button
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		await _card_shot("identity-card-global-" + theme, main, box, avatar)
		box.open_identity()
		if not await _wait(func() -> bool: return picker.labels().has("Sam Lee <sam@work.example>")):
			return false
		print("PICKER %s" % [picker.labels()])
		await _shot("commit-as-profiles-" + theme, box, picker, _above_summary(box, picker))
		picker.hide()

	# A profile picked is linked here; the card says so.
	box.open_identity()
	picker.choose_profile("Work")
	if not await _wait(func() -> bool: return String(session.commit_profile().get("how", "")) == "repository" \
			and box.identity().get("email", "") == "sam.lee@company.example"):
		return false
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		await _card_shot("identity-card-linked-" + theme, main, box, avatar)

	# Signing fails: git's error and Commit unsigned (nothing is committed).
	_git(repo, ["config", "user.signingkey", "BOGUS0KEY"])
	_git(repo, ["config", "commit.gpgsign", "true"])
	box.set_message("Fix login", "")
	box.commit()
	if not await _wait(func() -> bool: return not box.is_busy() and box.can_commit_unsigned()):
		return false
	print("UNSIGNED output=%s unsigned=%s anyway=%s" % [box.output_text().c_escape(), box.can_commit_unsigned(),
			box.can_commit_anyway()])
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		await _shot("commit-unsigned-" + theme, box)
	_git(repo, ["config", "--unset", "user.signingkey"])
	_git(repo, ["config", "--unset", "commit.gpgsign"])

	for value: Variant in Core.profiles_overview().get("profiles", []) as Array:
		var job: int = Core.remove_profile(String((value as Dictionary)["id"]))
		var done: Array[bool] = [false]
		var on_done: Callable = func(finished: int, _path: String, _label: String, _ok: bool, _error: Dictionary) -> void:
			if finished == job:
				done[0] = true
		Core.repository_job_finished.connect(on_done)
		await _wait(func() -> bool: return done[0])
		Core.repository_job_finished.disconnect(on_done)
	Core.library_remove(work)
	box.set_message("", "")
	box.save_draft()
	return true


static func _fill(form: ProfileForm, label: String, name_text: String, email: String) -> void:
	(form.field("label") as LineEdit).text = label
	(form.field("name") as LineEdit).text = name_text
	(form.field("email") as LineEdit).text = email
	(form.field("email") as LineEdit).text_changed.emit(email)


## The avatar's card drawn in above it.
func _card_shot(file_name: String, main: Main, box: CommitBox, avatar: Button) -> void:
	print("CARD %s" % avatar.tooltip_text.c_escape())
	var card: PanelContainer = PanelContainer.new()
	card.theme_type_variation = &"TooltipPanel"
	card.add_child(TooltipCard.from_text(avatar.tooltip_text))
	main.add_child(card)
	await get_tree().process_frame
	card.reset_size()
	card.position = avatar.get_global_rect().position - Vector2(0, card.size.y + 4)
	await _shot(file_name, box, null, Rect2i(), card.get_global_rect())
	card.queue_free()


## Where Commit as… opens: above the summary, in pixels.
func _above_summary(box: CommitBox, picker: IdentityPicker) -> Rect2i:
	var at: Vector2 = (box.find_child("Summary", true, false) as Control).get_global_rect().position
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	return Rect2i(Vector2i(at * scale) - Vector2i(0, picker.size.y), picker.size)


## Where a dialog centred on the window sits in it, in pixels.
func _centered(window: Window) -> Rect2i:
	var room: Vector2i = get_viewport().get_texture().get_size()
	return Rect2i(Vector2i((Vector2(room) - Vector2(window.size)) / 2.0), window.size)


static func _git(repo: String, args: PackedStringArray) -> void:
	OS.execute("git", PackedStringArray(["-C", repo]) + args)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("commit_box_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window, then a 2x crop of the commit box; `window` (a popup or a
## dialog, its own window) is drawn in at `where`, and the crop takes in it
## and `extra` too.
func _shot(file_name: String, box: CommitBox, window: Window = null, where: Rect2i = Rect2i(),
		extra: Rect2 = Rect2()) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var area: Rect2 = box.get_global_rect().grow(6)
	if extra.has_area():
		area = area.merge(extra.grow(6))
	if window != null:
		var drawn: Image = window.get_texture().get_image()
		drawn.convert(image.get_format())
		image.blit_rect(drawn, Rect2i(Vector2i.ZERO, drawn.get_size()), where.position)
		area = area.merge(Rect2(Vector2(where.position) / scale, Vector2(drawn.get_size()) / scale).grow(6))
	var stem: String = "%02d-%s" % [_step, file_name]
	_step += 1
	image.save_png(_out.path_join(stem + ".png"))
	var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale))
	rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	var crop: Image = image.get_region(rect)
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(stem + "-box.png"))
	print("SHOT ", _out.path_join(stem + ".png"))
