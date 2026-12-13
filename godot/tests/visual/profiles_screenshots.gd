extends Node
## The Commit profiles window in numbered shots, dark then light, each with
## a 2x copy of the window (dialogs drawn in the main window): the list with Work selected (SSH key, a folder
## chip, the overrides line), a GPG profile (gpg not found: its key id), an
## identity in use (Save as profile), a blank New profile, an edit's Save /
## Discard question, Use as global's and Remove's confirmations; then the
## window at its minimum size (dark). Each shot prints the list's lines and
## the form's values, the overrides line and the ⋯ menu, and the questions'
## lines.
## Pass --work=<empty directory> --out=<directory> and set GITBELLO_CONFIG and
## GIT_CONFIG_GLOBAL to scratch files before launching windowed (it quits
## without the latter). It builds two repositories and public keys in
## <work>, saves three profiles (one global, one linked) and removes them at
## the end; nothing is committed.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const IDENT_ENV: PackedStringArray = ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL",
		"GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL"]
const PROFILES_JOB: String = "write commit profiles"

var _out: String = ""
var _step: int = 1
var _finished: Array[int] = []


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	var global: String = OS.get_environment("GIT_CONFIG_GLOBAL")
	if work.is_empty() or _out.is_empty() or global.is_empty():
		printerr("profiles_screenshots: pass --work=<empty dir> --out=<directory> and set GIT_CONFIG_GLOBAL")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	# Dialogs drawn in the main window, title bars and all.
	get_viewport().gui_embed_subwindows = true
	for key: String in IDENT_ENV:
		OS.unset_environment(key)
	# The global identity a profile replaces; a missing gpg, so GPG takes a
	# key id and no gpg daemon starts.
	var no_gpg: String = work.path_join("no gpg here.exe").replace("\\", "/")
	_write(global, "[user]\n\tuseConfigOnly = true\n\tname = Sam Lee\n\temail = sam@laptop.local\n"
			+ "[gpg]\n\tprogram = %s\n" % no_gpg)
	var repo: String = work.path_join("gitbello")
	var clients: String = work.path_join("clients")
	var acme: String = clients.path_join("acme-storefront-with-a-long-name")
	_build_repo(repo, [])
	_build_repo(acme, ["user.name", "Sam Lee", "user.email", "s.lee@acme-industries.example"])
	var ssh: String = work.path_join("ssh")
	DirAccess.make_dir_recursive_absolute(ssh)
	_write(ssh.path_join("id_work.pub"), "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIK sam.lee@company.example\n")
	_write(ssh.path_join("id_personal.pub"), "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIL sam@home.example\n")
	Core.set_ssh_dir(ssh)
	Core.repository_job_finished.connect(func(job: int, _path: String, label: String, _ok: bool, _error: Dictionary) -> void:
		if label == PROFILES_JOB:
			_finished.append(job))

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	Core.library_add(acme)
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready()):
		return
	page.show_view(WorktreeView.View.CHANGES)

	# Three profiles: Personal global, Work for the clients folder, Open
	# source linked to this repository.
	var personal: String = await _save({"label": "Personal", "name": "Sam Lee", "email": "sam@home.example",
			"signing": "ssh", "key": ssh.path_join("id_personal.pub"), "folders": PackedStringArray()})
	var work_id: String = await _save({"label": "Work", "name": "Sam Lee", "email": "sam.lee@company.example",
			"signing": "ssh", "key": ssh.path_join("id_work.pub"),
			"folders": PackedStringArray([clients.replace("\\", "/")])})
	var oss: String = await _save({"label": "Open source", "name": "Sam Lee", "email": "sam.lee@users.noreply.example",
			"signing": "gpg", "key": "3AA5C34371567BD2", "folders": PackedStringArray()})
	if personal.is_empty() or work_id.is_empty() or oss.is_empty():
		return
	if not await _job(Core.use_profile_as_global(personal)):
		return
	var link: int = session.link_profile(oss)
	if not await _wait(func() -> bool: return String(session.commit_profile().get("id", "")) == oss):
		print("LINK job %d did not take" % link)
		return

	var dialog: CommitProfilesDialog = main.profiles_dialog()
	dialog.open(session)
	var form: ProfileForm = dialog.form()
	var work_key: String = "profile:" + work_id
	var use_key: String = ProfileRow.row_key({"name": "Sam Lee", "email": "s.lee@acme-industries.example"}, false)
	if not await _wait(func() -> bool: return dialog.row(use_key) != null \
			and bool(Core.signing_keys().get("loaded", false))):
		return
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		dialog.request_select(work_key)
		if not await _wait(func() -> bool: return not form.overrides_text().is_empty()):
			return
		await _shot("work-ssh-folder-overrides-" + theme, dialog)
		dialog.request_select("profile:" + oss)
		await _shot("gpg-key-id-" + theme, dialog)
		dialog.request_select(use_key)
		await _shot("in-use-save-as-profile-" + theme, dialog)
		dialog.request_select("new")
		await _shot("new-profile-" + theme, dialog)
		dialog.request_select(work_key)
		var name_line: LineEdit = form.field("name") as LineEdit
		name_line.text = "Sam R. Lee"
		name_line.text_changed.emit(name_line.text)
		dialog.request_select("profile:" + personal)
		await _shot("save-discard-" + theme, dialog, dialog.leave_question())
		dialog.answer("discard")
		dialog.request_select(work_key)
		await get_tree().process_frame
		dialog.confirm_global()
		await _shot("use-as-global-" + theme, dialog, dialog.confirmation())
		dialog.confirmation().hide()
		dialog.confirm_remove()
		await _shot("remove-" + theme, dialog, dialog.confirmation())
		dialog.confirmation().hide()

	# The smallest the window gets, with the long folder and email trimmed.
	Actions.run_action(&"view.theme_dark")
	dialog.size = dialog.min_size
	dialog.position = Vector2i(Vector2(get_viewport().get_visible_rect().size - Vector2(dialog.size)) / 2.0)
	dialog.request_select(work_key)
	await _shot("minimum-size-dark", dialog)

	dialog.hide()
	for id: String in [oss, work_id, personal]:
		await _job(Core.remove_profile(id))
	Core.library_remove(acme)
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## Saves a profile and waits for its files; returns its id ("" on failure).
func _save(values: Dictionary) -> String:
	var all: Dictionary = values.duplicate()
	all["id"] = ""
	var result: Dictionary = Core.save_profile(all)
	if not String(result.get("error", "")).is_empty():
		printerr("profiles_screenshots: cannot save %s: %s" % [values["label"], result])
		get_tree().quit(1)
		return ""
	if not await _job(int(result["job"])):
		return ""
	return String(result["id"])


func _job(job: int) -> bool:
	return await _wait(func() -> bool: return _finished.has(job))


func _build_repo(repo: String, config: Array) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	for i: int in range(0, config.size(), 2):
		_git(repo, ["config", String(config[i]), String(config[i + 1])])
	_write(repo.path_join("README.md"), "# %s\n" % repo.get_file())
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Base", "-c", "user.email=base@example.com", "commit", "-q", "-m", "base"])


static func _git(repo: String, args: PackedStringArray) -> void:
	OS.execute("git", PackedStringArray(["-C", repo]) + args)


static func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("profiles_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The main window (the profiles window and `over`, a question, are drawn in
## it), then a 2x copy of the profiles window with its title (and the
## question).
func _shot(file_name: String, dialog: CommitProfilesDialog, over: Window = null) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	print("SHOT %s" % file_name)
	for line: String in dialog.lines():
		print("  ", line)
	var form: ProfileForm = dialog.form()
	print("  FORM %s mode=%s save=%s(%s) menu=%s" % [form.values(), form.mode, form.save_button().text,
			form.save_button().tooltip_text, form.menu_labels()])
	print("  KEYS %s" % [form.key_items()])
	print("  OVERRIDES %s" % form.overrides_text())
	if over != null:
		var form_dialog: FormDialog = over as FormDialog
		if form_dialog != null:
			print("  ASK %s: %s %s" % [over.title, form_dialog.item_texts(), form_dialog.button_texts()])
		else:
			print("  ASK %s" % (over as AcceptDialog).dialog_text)
	RenderingServer.force_draw(false)
	var image: Image = get_viewport().get_texture().get_image()
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var area: Rect2 = _framed(dialog)
	if over != null:
		area = area.merge(_framed(over))
	var stem: String = "%02d-%s" % [_step, file_name]
	_step += 1
	image.save_png(_out.path_join(stem + ".png"))
	var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale).grow(6.0))
	var crop: Image = image.get_region(rect.intersection(Rect2i(Vector2i.ZERO, image.get_size())))
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(stem + "-window.png"))
	print("  -> ", _out.path_join(stem + ".png"))


## An embedded window's rectangle with its title bar, in the main window.
static func _framed(window: Window) -> Rect2:
	var title: float = float(window.get_theme_constant(&"title_height", &"Window"))
	return Rect2(Vector2(window.position) - Vector2(0.0, title), Vector2(window.size) + Vector2(0.0, title))
