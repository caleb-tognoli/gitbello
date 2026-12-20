extends Node
## Repository → Tags… and Remotes… (UX.md Tags, Remotes).
## Tags… in numbered shots, dark then light, each
## window with a 2x copy; every shot prints the rows (name, chip, text, age),
## the hint and the toolbar (New, Push with its count), popups are drawn in with their items printed.
## Dark: before a fetch (the Not fetched yet hint, no chips), the fetched list
## (pushed, local, differs, a tag only origin has, muted), an annotated tag's
## tooltip card (drawn in), the filter matching a message, the options
## popover with Show, Not pushed, a local tag's menu, a remote-only tag's
## menu, Push all tags' form (one tag ticked, the differing one greyed), Delete
## on origin…'s question, no match, and a repository without tags. Light: the
## list, the card, a menu, the form and the empty window.
## Remotes… in numbered shots, dark then light, each with a 2x copy; every
## shot prints the rows and the toolbar. Dark: the rows (a remote on each
## known host with its logo, never fetched, a self-hosted GitLab and a local
## one; the default chip; origin's push URL after ↑), the six logos at 1x and
## 2x, a row's tooltip card and menu (drawn in), the self-hosted remote's menu
## with Web pages ▸ drawn in beside it, the filter and no match, Push URL…'s and Add's
## forms, a local remote added and fetched (its toast) and a repository
## without remotes. Light: the rows, the card, the menu, Web pages ▸, Push
## URL… and the empty window.
## Builds its own repositories with remotes in `--work`: an empty throwaway
## folder only, with `GITBELLO_CONFIG` set to a scratch file (auto-fetch off,
## so the remotes on the web are never asked); nothing is pushed, fetched
## one tag or deleted, and forms are cancelled but Add's (a local remote).
## `-- --work=<empty dir> --out=<dir> [--only=tags|remotes]`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const IDENTITY: PackedStringArray = ["-c", "user.name=Ada Lovelace", "-c", "user.email=ada@example.com"]

var _main: Main
var _out: String = ""
var _step: int = 0
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var work: String = ""
	var only: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--only="):
			only = arg.trim_prefix("--only=")
	if _out.is_empty() or work.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("manage_windows_screenshots: pass --work=<empty dir> --out=<dir>, with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 760)
	if only.is_empty() or only == "tags":
		await _tags(work)
	if only.is_empty() or only == "remotes":
		await _remotes(work)
	get_tree().quit()


# --- Tags… ----------------------------------------------------------------------

func _tags(work: String) -> void:
	var repo: String = work.path_join("app")
	var bare: String = work.path_join("bare")
	_build_tags_repo(work, repo)
	DirAccess.make_dir_recursive_absolute(bare)
	_git(bare, ["init", "-q", "-b", "main"])
	_write(bare, "a.txt", "a\n")
	_commit(bare, "First")
	Actions.run_action(&"view.theme_dark")
	var page: RepoTab = _main.open_repo(repo)
	var session: RepoSession = page.session
	await _until(func() -> bool: return session.is_ready())
	var dialog: TagsDialog = _main.tags_dialog()

	Actions.run_action(&"repo.tags")
	await _until(func() -> bool:
		return (dialog.rows().size() == 6 and dialog.hint_text() == "Not fetched yet"
				and not dialog.tool_button("new").disabled))
	await _shot_window(dialog, "tags-not-fetched", dialog)
	dialog.hint_button().pressed.emit()
	await _until(func() -> bool: return dialog.rows().size() == 8)
	dialog.list().select_key("v2.0")
	await _shot_window(dialog, "tags", dialog)
	await _shot_card(dialog, "v2.0", "tags-tooltip")
	dialog.filter_field().set_text("release")
	await _shot_window(dialog, "tags-filtered", dialog)
	dialog.filter_field().set_text("")
	dialog.filter_field().open_options()
	await _frames(5)
	var popover: OptionsPopover = dialog.filter_field().options_popover()
	await _shot_window(dialog, "tags-options", dialog, popover, Vector2(popover.position - dialog.position))
	popover.hide()
	dialog.set_show("local")
	await _shot_window(dialog, "tags-not-pushed", dialog)
	dialog.set_show("all")
	await _shot_menu_of(dialog, "v2.1", "tags-menu")
	await _shot_menu_of(dialog, "nightly", "tags-remote-menu")
	await _shot_push_all(page, "tags-push-all")
	page.ops().delete_remote_tag("nightly")
	await _shot_window(page.ops().confirm_dialog(), "tags-delete-on-origin", dialog)
	page.ops().confirm_dialog().hide()
	dialog.filter_field().set_text("zzz")
	await _shot_window(dialog, "tags-no-match", dialog)
	dialog.filter_field().set_text("")
	dialog.hide()

	var empty: RepoTab = _main.open_repo(bare)
	await _until(func() -> bool: return empty.session.is_ready())
	Actions.run_action(&"repo.tags")
	await _frames(20)
	await _shot_window(dialog, "tags-empty", dialog)
	dialog.hide()

	# Light.
	Actions.run_action(&"view.theme_light")
	_main.open_repo(repo)
	await _frames(10)
	Actions.run_action(&"repo.tags")
	await _until(func() -> bool: return dialog.rows().size() == 8)
	dialog.list().select_key("v2.0")
	await _shot_window(dialog, "tags-light", dialog)
	await _shot_card(dialog, "v2.0", "tags-tooltip-light")
	await _shot_menu_of(dialog, "v2.1", "tags-menu-light")
	await _shot_push_all(page, "tags-push-all-light")
	dialog.hide()
	_main.open_repo(bare)
	await _frames(10)
	Actions.run_action(&"repo.tags")
	await _frames(20)
	await _shot_window(dialog, "tags-empty-light", dialog)
	dialog.hide()
	Actions.run_action(&"view.theme_dark")


## A repository with origin and tags over a few months: v1.0 and v2.0
## annotated and pushed (v2.0 with a long message), v1.1 lightweight and
## pushed, v2.1 and v2.2-rc local, `moved` moved since it was pushed, and
## `nightly` and `old-ci` only on origin (one on a commit this repository
## has, one on a commit it lacks).
func _build_tags_repo(work: String, repo: String) -> void:
	var origin: String = work.path_join("origin.git")
	var other: String = work.path_join("other")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(work, ["init", "-q", "--bare", "-b", "main", origin])
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["remote", "add", "origin", origin])
	_git(repo, ["config", "remote.origin.tagOpt", "--no-tags"])
	var day: int = 86400
	var now: int = int(Time.get_unix_time_from_system())
	_write(repo, "app.txt", "one\n")
	_commit(repo, "Add the parser", now - 120 * day)
	_tag(repo, ["-a", "v1.0", "-m", "Release 1.0\n\nFirst public release."], now - 120 * day)
	_write(repo, "app.txt", "two\n")
	_commit(repo, "Fix the tokenizer on empty lines", now - 90 * day)
	_tag(repo, ["v1.1"], now - 90 * day)
	_tag(repo, ["-a", "moved", "-m", "Staging build"], now - 80 * day)
	_write(repo, "app.txt", "three\n")
	_commit(repo, "Add incremental parsing", now - 30 * day)
	_tag(repo, ["-a", "v2.0", "-m", "Release 2.0\n\nIncremental parsing, a faster tokenizer and\n"
			+ "better error messages.\n\n- Parses only what changed\n- Reports the line of a syntax error"],
			now - 30 * day)
	_git(repo, ["push", "-q", "origin", "main", "v1.0", "v1.1", "moved", "v2.0"])
	_git(work, ["clone", "-q", origin, other])
	_git(other, ["tag", "nightly", "main"])
	_write(other, "ci.txt", "ci\n")
	_commit(other, "CI tweak", now - 20 * day)
	_git(other, ["tag", "old-ci"])
	_git(other, ["push", "-q", "origin", "nightly", "old-ci"])
	_write(repo, "app.txt", "four\n")
	_commit(repo, "Cache parse trees", now - 5 * day)
	_tag(repo, ["-a", "v2.1", "-m", "Release 2.1"], now - 5 * day)
	_tag(repo, ["-f", "-a", "moved", "-m", "Staging build"], now - 4 * day)
	_write(repo, "app.txt", "five\n")
	_commit(repo, "Try a new error layout", now - 3600)
	_tag(repo, ["v2.2-rc"], now - 3600)


# --- Remotes… -------------------------------------------------------------------

const HOSTS: Array[Array] = [
	["origin", "https://github.com/ada/parser.git"],
	["upstream", "https://gitlab.com/lovelace/parser.git"],
	["team", "git@bitbucket.org:analytical/parser.git"],
	["work", "https://dev.azure.com/engine/notes/_git/parser"],
	["mirror", "https://codeberg.org/ada/parser.git"],
	["tea", "https://gitea.com/ada/parser.git"],
	# Self-hosted: its kind guessed from the host name.
	["corp", "https://gitlab.corp.example/ada/parser.git"],
]


func _remotes(work: String) -> void:
	var repo: String = work.path_join("remotes")
	var nas: String = work.path_join("nas.git")
	var fork: String = work.path_join("fork.git")
	var bare: String = work.path_join("no-remotes")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, "app.txt", "one\n")
	_commit(repo, "Add the parser")
	for entry: Array in HOSTS:
		_git(repo, ["remote", "add", String(entry[0]), String(entry[1])])
	_git(repo, ["config", "remote.origin.pushurl", "git@github.com:ada/parser.git"])
	for dir: String in [nas, fork]:
		_git(work, ["init", "-q", "--bare", "-b", "main", dir])
		_git(repo, ["push", "-q", dir, "main"])
	_git(repo, ["remote", "add", "nas", nas])
	DirAccess.make_dir_recursive_absolute(bare)
	_git(bare, ["init", "-q", "-b", "main"])
	_write(bare, "a.txt", "a\n")
	_commit(bare, "First")

	Actions.run_action(&"view.theme_dark")
	var page: RepoTab = _main.open_repo(repo)
	await _until(func() -> bool: return page.session.is_ready())
	var dialog: RemotesDialog = _main.remotes_dialog()
	Actions.run_action(&"repo.remotes")
	await _until(func() -> bool: return dialog.rows().size() == 8)
	dialog.list().select_key("origin")
	await _shot_window(dialog, "remotes", dialog)
	_shot_logos("remotes-host-logos")
	await _shot_card(dialog, "origin", "remotes-tooltip")
	await _shot_menu_of(dialog, "origin", "remotes-menu")
	await _shot_menu_of(dialog, "corp", "remotes-web-pages", tr("Web pages"))
	dialog.filter_field().set_text("lab")
	await _shot_window(dialog, "remotes-filtered", dialog)
	dialog.filter_field().set_text("zzz")
	await _shot_window(dialog, "remotes-no-match", dialog)
	dialog.filter_field().set_text("")
	await _shot_form(page, func() -> void: page.ops().edit_push_url("origin"), "remotes-push-url", dialog)
	await _shot_form(page, func() -> void: page.ops().add_remote(), "remotes-add", dialog)
	# Add for real: a local remote, fetched at once.
	page.ops().add_remote()
	var form: FormDialog = page.ops().form()
	(form.field("name") as LineEdit).text = "fork"
	(form.field("url") as LineEdit).text = fork
	form.submit()
	await _until(func() -> bool:
		return dialog.rows().size() == 9 and not _git(repo, ["for-each-ref", "refs/remotes/fork/main"]).is_empty())
	dialog.list().select_key("fork")
	await _frames(20)
	await _shot_window(dialog, "remotes-added", dialog, null, Vector2.ZERO, true)
	dialog.hide()
	var empty: RepoTab = _main.open_repo(bare)
	await _until(func() -> bool: return empty.session.is_ready())
	Actions.run_action(&"repo.remotes")
	await _frames(20)
	await _shot_window(dialog, "remotes-empty", dialog)
	dialog.hide()

	# Light.
	Actions.run_action(&"view.theme_light")
	_main.open_repo(repo)
	await _frames(10)
	Actions.run_action(&"repo.remotes")
	await _until(func() -> bool: return dialog.rows().size() == 9)
	dialog.list().select_key("origin")
	await _shot_window(dialog, "remotes-light", dialog)
	await _shot_card(dialog, "origin", "remotes-tooltip-light")
	await _shot_menu_of(dialog, "origin", "remotes-menu-light")
	await _shot_menu_of(dialog, "corp", "remotes-web-pages-light", tr("Web pages"))
	await _shot_form(page, func() -> void: page.ops().edit_push_url("origin"), "remotes-push-url-light", dialog)
	dialog.hide()
	_main.open_repo(bare)
	await _frames(10)
	Actions.run_action(&"repo.remotes")
	await _frames(20)
	await _shot_window(dialog, "remotes-empty-light", dialog)
	dialog.hide()
	Actions.run_action(&"view.theme_dark")


## The six host logos and the remote icon as the dark theme draws them, at
## 1x and 2x, each 6x.
func _shot_logos(step: String) -> void:
	var names: PackedStringArray = ["HostGitHub", "HostGitLab", "HostBitbucket", "HostAzureDevOps",
		"HostCodeberg", "HostGitea", "GitRemote"]
	var zoom: int = 6
	var cell: int = 60
	var sheet: Image = Image.create(names.size() * cell * zoom, 40 * zoom, false, Image.FORMAT_RGBA8)
	sheet.fill(AppTheme.palette(false).background)
	for i: int in names.size():
		var text: String = FileAccess.get_file_as_string("res://themes/icons/%s.svg" % names[i])
		for scale: int in [1, 2]:
			var img: Image = Image.new()
			img.load_svg_from_string(text, float(scale))
			img.convert(Image.FORMAT_RGBA8)
			img.resize(img.get_width() * zoom, img.get_height() * zoom, Image.INTERPOLATE_NEAREST)
			sheet.blend_rect(img, Rect2i(Vector2i.ZERO, img.get_size()),
					Vector2i((i * cell + 4 + (scale - 1) * 22) * zoom, 4 * zoom))
	print("SHOT ", _save(sheet, step), " · ", ", ".join(names))


## The form `open` opens, over the Remotes window, then cancelled.
func _shot_form(page: RepoTab, open: Callable, step: String, dialog: ManageWindow) -> void:
	open.call()
	var form: FormDialog = page.ops().form()
	await _frames(10)
	var fields: PackedStringArray = PackedStringArray()
	for key: String in ["name", "url"]:
		var line: LineEdit = form.field(key) as LineEdit
		if line != null:
			fields.append("%s=%s (%s)" % [key, line.text, line.placeholder_text])
	print("  form: ", form.title, " · ", " | ".join(fields), " · OK ", form.get_ok_button().text)
	await _shot_window(form, step, dialog)
	form.hide()


# --- Shots ----------------------------------------------------------------------

## Row `tag_name`'s tooltip card, drawn in under the row.
func _shot_card(dialog: ManageWindow, tag_name: String, step: String) -> void:
	var list: ManageList = dialog.list()
	var index: int = list.index_of(tag_name)
	var text: String = String(list.tooltip_for.call(index))
	var panel: PanelContainer = PanelContainer.new()
	panel.theme_type_variation = &"TooltipPanel"
	panel.add_child(TooltipCard.from_text(text))
	dialog.add_child(panel)
	panel.top_level = true
	var top: float = list.row_height() * (index + 1) + 4
	panel.position = list.get_global_rect().position + Vector2(160, 0)
	await _frames(2)
	# Under the row when it fits, else from the list's top.
	var room: float = float(dialog.size.y) - list.get_global_rect().position.y - panel.size.y
	panel.position.y += top if top <= room else 4.0
	print("  card: ", text.replace("\n", " | "))
	await _shot_window(dialog, step, dialog)
	panel.queue_free()


## With `beside`, that item's submenu drawn in beside the menu.
func _shot_menu_of(dialog: ManageWindow, tag_name: String, step: String, beside: String = "") -> void:
	var list: ManageList = dialog.list()
	var index: int = list.index_of(tag_name)
	list.select_only(index)
	var more: Rect2 = list.more_rect(index)
	var at: Vector2 = list.get_screen_position() + Vector2(more.position.x, more.end.y)
	dialog.call(&"show_menu_of", tag_name, at)
	var menu: ActionMenu = dialog.call(&"menu") as ActionMenu
	await _frames(5)
	var child: ActionMenu = menu.submenu(beside) if not beside.is_empty() else null
	if child != null:
		child.popup(Rect2i(Vector2i(-10000, -10000), Vector2i.ZERO))
		await _frames(5)
		print("  %s: %s" % [beside, _items(child)])
	await _shot_window(dialog, step, dialog, menu, list.get_global_rect().position
			+ Vector2(more.position.x, more.end.y), false, child)
	if child != null:
		child.hide()
	menu.hide()


func _shot_push_all(page: RepoTab, step: String) -> void:
	page.ops().push_all_tags()
	var form: FormDialog = page.ops().form()
	await _frames(10)
	print("  form: ", " | ".join(form.item_texts()), " · OK ", form.get_ok_button().text)
	await _shot_window(form, step, _main.tags_dialog())
	form.hide()


## `window`, with `popup` drawn in at `popup_at` (in the window), then a 2x
## copy.
## With `whole`, the main window behind it (a toast shows there).
func _shot_window(window: Window, step: String, dialog: ManageWindow, popup: Window = null,
		popup_at: Vector2 = Vector2.ZERO, whole: bool = false, beside: Window = null) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	var image: Image = window.get_texture().get_image()
	if whole:
		var back: Image = root.get_texture().get_image()
		back.convert(image.get_format())
		# Centred over the app, as the window opens (the app sits off screen).
		var at: Vector2i = Vector2i((Vector2(back.get_size() - image.get_size()) / 2.0).floor())
		back.blit_rect(image, Rect2i(Vector2i.ZERO, image.get_size()), at)
		image = back
	if popup != null and popup.visible:
		var drawn: Image = popup.get_texture().get_image()
		drawn.convert(image.get_format())
		var where: Vector2i = Vector2i(popup_at)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - drawn.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - drawn.get_height()))
		image.blit_rect(drawn, Rect2i(Vector2i.ZERO, drawn.get_size()), where)
		if beside != null:
			var side: Image = beside.get_texture().get_image()
			side.convert(image.get_format())
			# Right of the menu, or left of it when the window is too narrow.
			var at_side: Vector2i = where + Vector2i(drawn.get_width() - 4, 0)
			if at_side.x + side.get_width() > image.get_width():
				at_side.x = where.x - side.get_width() + 4
			at_side.x = clampi(at_side.x, 0, maxi(0, image.get_width() - side.get_width()))
			at_side.y = clampi(at_side.y, 0, maxi(0, image.get_height() - side.get_height()))
			image.blit_rect(side, Rect2i(Vector2i.ZERO, side.get_size()), at_side)
		if popup is ActionMenu:
			print("  menu: ", _items(popup as ActionMenu))
	var path: String = _save(image, step)
	var big: Image = image.duplicate() as Image
	big.resize(image.get_width() * 2, image.get_height() * 2, Image.INTERPOLATE_NEAREST)
	big.save_png(path.trim_suffix(".png") + "-2x.png")
	print("SHOT ", path, " · ", window.title)
	if window == dialog:
		print("  rows: ", " | ".join(dialog.rows()))
		var push: Button = dialog.tool_button("push_all")
		var first: Button = dialog.tool_button("new") if dialog.tool_button("new") != null else dialog.tool_button("add")
		print("  hint: ", dialog.hint_text(), " · toolbar: ", first.text,
				(" · %s %d" % [push.text, (push.get_child(0) as CountBadge).count]) if push != null and push.visible else "",
				" · empty: ", dialog.empty_state().visible)


func _items(menu: ActionMenu) -> String:
	var items: PackedStringArray = PackedStringArray()
	for i: int in menu.item_count:
		if not menu.is_item_separator(i):
			items.append(("● " if menu.is_item_checked(i) else "") + menu.get_item_text(i)
					+ (" (greyed: %s)" % menu.get_item_tooltip(i) if menu.is_item_disabled(i) else ""))
	return ", ".join(items)


func _save(image: Image, step: String) -> String:
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	return path


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		printerr("manage_windows_screenshots: timed out at shot %d" % _step)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


# --- Git ------------------------------------------------------------------------

func _write(repo: String, path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(repo.path_join(path), FileAccess.WRITE)
	file.store_string(text)
	file.close()


## Commits everything, dated `when` (unix seconds; now when 0).
func _commit(repo: String, message: String, when: int = 0) -> void:
	_git(repo, ["add", "-A"])
	var date: PackedStringArray = ["-c", "user.useConfigOnly=false"]
	if when > 0:
		OS.set_environment("GIT_COMMITTER_DATE", "@%d +0000" % when)
		OS.set_environment("GIT_AUTHOR_DATE", "@%d +0000" % when)
	_git(repo, IDENTITY + date + PackedStringArray(["commit", "-q", "-m", message]))
	OS.unset_environment("GIT_COMMITTER_DATE")
	OS.unset_environment("GIT_AUTHOR_DATE")


## Tags with `args`, the tagger dated `when`.
func _tag(repo: String, args: PackedStringArray, when: int) -> void:
	OS.set_environment("GIT_COMMITTER_DATE", "@%d +0000" % when)
	_git(repo, IDENTITY + PackedStringArray(["tag"]) + args)
	OS.unset_environment("GIT_COMMITTER_DATE")


func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
