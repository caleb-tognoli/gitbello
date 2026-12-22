extends Node
## The ignore rules viewer, "Ignored files", templates and the folder hint, one numbered screenshot per
## step, actions included: the folder hint, its close menu and what Ignore
## does; Repository → Ignore rules… on each file (chips: Global, My computer,
## .gitignore, nested), a chip's menu, the Add form, its ▾ template popover
## (Suggested from the project's files, filtered, light) and template rules before
## and after adding, a Global template's form (Where: Global), Stop tracking
## asked and done, a rule removed, the light theme; the filter's "Ignored
## files" chip lit over the rows it lists (light, dark), the rows, their menu and Stop ignoring; Hide my edits on a tracked file (the Ignore ▸
## submenu, the toast, its muted row and menu, the viewer's "Edits hidden"
## chip, dark and light, and the toast of a switch they block); the Ignore
## dialog's Where choices and a rule added to the global file; then a second
## repository with 30,000 ignored files, whose first opening shows the rules
## before git has checked them (the loading line; the counts already show when
## the checks end before the shot), dark then light, once checked, and opened
## again (the last counts at once), dark then light. Pass
## --work=<empty directory> --out=<dir> and launch
## windowed with GITBELLO_CONFIG and GIT_CONFIG_GLOBAL set to scratch files:
## it builds a repository in <work> and sets `core.excludesFile` in that
## global config (it quits without one).

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _out: String = ""
var _step: int = 0


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GIT_CONFIG_GLOBAL").is_empty():
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = work.path_join("game")
	var global_file: String = work.path_join("global ignore")
	_build_repo(repo, global_file)
	get_viewport().gui_embed_subwindows = true
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	# The shell may place the window: off the screen again.
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.change_index("notes.txt") >= 0):
		get_tree().quit(3)
		return
	Actions.run_action(&"view.theme_dark")
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	var list: ChangeList = changes.list()
	var ops: IgnoreOps = changes.ignore_ops()
	var gitignore: String = repo.path_join(".gitignore")

	# The folder hint: the button, its close menu, then Ignore.
	await _wait(func() -> bool: return changes.hint_bar().visible)
	await _shot("hint")
	changes.open_hint_menu()
	await _shot("hint-close-menu")
	changes.hint_menu().hide()
	changes.ignore_hint_folder()
	await _wait(func() -> bool: return (_read(gitignore).contains("/node_modules/")
			and session.change_index("node_modules/pkg-0/index.js") < 0))
	await _shot("hint-ignored")

	# The viewer: each file as a chip, what a line hides beside the lines.
	Actions.run_action(&"repo.ignore_rules")
	var dialog: IgnoreRulesDialog = main.ignore_rules_dialog()
	await _wait(func() -> bool: return dialog.sources().size() >= 4 and not dialog.loading())
	dialog.select_line_text("*.log")
	await _shot("viewer-root-rule")
	dialog.select_line_text("/build/")
	await _shot("viewer-folder-rule")
	for entry: Array in [[3, "viewer-nested"], [1, "viewer-my-computer"], [0, "viewer-global"]]:
		dialog.select_source(int(entry[0]))
		await _shot(String(entry[1]))
	var chip: IgnoreSourceChip = dialog.chip(0)
	chip.menu_requested.emit(chip.get_screen_position() + Vector2(12.0, chip.size.y))
	await _shot("chip-menu")
	dialog.chip_menu().hide()

	# Add: the form, the ▾ templates, a template's missing lines, then added.
	dialog.select_source(2)
	var form: FormDialog = ops.form()
	dialog.press("add")
	await _wait(func() -> bool: return form.visible)
	await _shot("add-form")
	form.hide()
	dialog.press("add_more")
	print("TEMPLATES ", dialog.add_popover().row_labels().slice(0, 8))
	await _shot("add-templates")
	dialog.add_popover().set_filter("vis")
	print("FILTERED ", dialog.add_popover().row_labels())
	await _shot("add-templates-filtered")
	dialog.add_popover().set_filter("")
	dialog.add_popover().choose("Godot")
	await _wait(func() -> bool: return form.visible and not ops.preview().is_empty())
	await _shot("add-template-form")
	form.submit()
	await _wait(func() -> bool: return _read(gitignore).contains(".godot/") and dialog.lines().size() > 8)
	await _shot("template-added")
	# A template from GitHub's Global folder: Where starts on Global.
	dialog.press("add_more")
	dialog.add_popover().choose("macOS")
	await _wait(func() -> bool: return form.visible and not ops.preview().is_empty())
	print("WHERE ", (form.field("where") as OptionButton).get_item_text((form.field("where") as OptionButton).selected))
	await _shot("add-global-template-form")
	form.hide()

	# Stop tracking: asked, then done.
	dialog.select_line_text("*.log")
	dialog.press("untrack")
	await _shot("stop-tracking")
	ops.untrack_confirmation().get_ok_button().pressed.emit()
	await _wait(func() -> bool: return dialog.recap().begins_with("3 files") and not dialog.recap().contains("tracked"))
	await _shot("stop-tracking-done")

	# Remove rule.
	dialog.select_line_text("unused/")
	await _shot("remove-rule")
	dialog.press("remove")
	await _wait(func() -> bool: return not _read(gitignore).contains("unused/") and not dialog.select_line_text("unused/"))
	await _shot("remove-rule-done")
	Actions.run_action(&"view.theme_light")
	dialog.select_line_text("*.log")
	await _shot("viewer-light")
	dialog.press("add_more")
	await _shot("add-templates-light")
	dialog.add_popover().hide()
	Actions.run_action(&"view.theme_dark")
	dialog.hide()

	# Ignored files lit: muted rows at the end, their menu, Stop ignoring.
	changes.filter_field().set_option("ignored", true)
	await _wait(func() -> bool: return session.change_index("a.log") >= 0)
	var row: int = session.change_index("a.log")
	list.select_only(row)
	for theme: String in ["light", "dark"]:
		Actions.run_action(StringName("view.theme_" + theme))
		changes.filter_field().open_options()
		await _shot("ignored-files-chip-" + theme)
		changes.filter_field().options_popover().hide()
		# A popover just closed does not reopen at once.
		await get_tree().create_timer(0.5).timeout
	await _shot("ignored-files-listed")
	_right_click(list.global_position + Vector2(list.size.x / 3.0, (float(row) + 0.5) * list.row_height()))
	await _wait(func() -> bool: return changes.context_menu().visible)
	await _shot("ignored-file-menu")
	changes.context_menu().hide()
	Actions.run_action(&"changes.stop_ignoring")
	await _wait(func() -> bool:
		var at_row: int = session.change_index("a.log")
		return at_row >= 0 and not bool(list.row(at_row).get("ignored", false)))
	await _shot("stop-ignoring-done")

	# Hide my edits: the Ignore ▸ submenu, done, its row and menu, the viewer.
	var config: String = "config/local.json"
	main.toasts().close_all()
	row = session.change_index(config)
	list.select_only(row)
	_right_click(list.global_position + Vector2(list.size.x / 3.0, (float(row) + 0.5) * list.row_height()))
	await _wait(func() -> bool: return changes.context_menu().visible)
	var menu: ActionMenu = changes.context_menu()
	var ignore_menu: ActionMenu = menu.submenu("Ignore")
	for i: int in menu.item_count:
		if menu.get_item_text(i) == "Ignore":
			menu.set_focused_item(i)
	ignore_menu.position = menu.position + Vector2i(menu.size.x - 4, 0)
	ignore_menu.popup()
	print("IGNORE SUBMENU ", ignore_menu.labels())
	await _shot("hide-edits-menu")
	ignore_menu.hide()
	menu.hide()
	Actions.run_action(&"changes.hide_edits")
	await _wait(func() -> bool:
		var at_row: int = session.change_index(config)
		return at_row >= 0 and bool(list.row(at_row).get("edits_hidden", false)))
	row = session.change_index(config)
	list.select_only(row)
	await _shot("hide-edits-done")
	_right_click(list.global_position + Vector2(list.size.x / 3.0, (float(row) + 0.5) * list.row_height()))
	await _wait(func() -> bool: return changes.context_menu().visible)
	print("HIDDEN ROW MENU ", changes.context_menu().labels(true))
	await _shot("hidden-edits-menu")
	changes.context_menu().hide()
	Actions.run_action(&"repo.ignore_rules")
	await _wait(func() -> bool: return dialog.visible and dialog.edits_chip() != null)
	dialog.select_edits()
	dialog.select_line_text(config)
	await _shot("viewer-edits-hidden")
	Actions.run_action(&"view.theme_light")
	await _shot("viewer-edits-hidden-light")
	dialog.hide()
	await _shot("hidden-edits-row-light")
	Actions.run_action(&"view.theme_dark")
	# A switch to a branch that changed the file: git refuses, the toast says why.
	main.toasts().close_all()
	session.checkout_branch("settings", "keep")
	await _wait(func() -> bool: return main.find_children("*", "Button", true, false).any(
			func(node: Node) -> bool: return (node as Button).text == tr("Show edits again") and (node as Button).is_visible_in_tree()))
	await _shot("switch-blocked-toast")
	Actions.run_action(&"view.theme_light")
	await _shot("switch-blocked-toast-light")
	Actions.run_action(&"view.theme_dark")
	changes.filter_field().set_option("ignored", false)

	# The Ignore dialog's Where choices, then a rule in the global file.
	await _wait(func() -> bool: return session.change_index("notes.txt") >= 0)
	list.select_only(session.change_index("notes.txt"))
	Actions.run_action(&"changes.ignore")
	await _wait(func() -> bool: return ops.form().visible)
	var where: OptionButton = ops.form().field("where") as OptionButton
	where.show_popup()
	await _shot("where-choices")
	where.get_popup().hide()
	where.select(IgnoreOps.GLOBAL)
	where.item_selected.emit(IgnoreOps.GLOBAL)
	await _wait(func() -> bool: return not ops.preview().is_empty())
	await _shot("where-global")
	ops.form().submit()
	await _wait(func() -> bool: return _read(global_file).contains("notes.txt") and session.change_index("notes.txt") < 0)
	await _shot("global-added")
	ops.form().hide()

	# A repository with many ignored files: its first opening lists the lines
	# before git has checked them, the counts blank under the loading line.
	var big: String = work.path_join("big")
	_build_big(big)
	var big_page: RepoTab = main.open_repo(big)
	if not await _wait(func() -> bool: return big_page.session.is_ready()):
		get_tree().quit(4)
		return
	var big_session: RepoSession = big_page.session
	var started: int = Time.get_ticks_msec()
	Actions.run_action(&"repo.ignore_rules")
	await _wait(func() -> bool: return dialog.visible and big_session.ignore_sources().size() >= 3)
	await get_tree().create_timer(0.25).timeout
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		print("LOADING ", theme, " ", dialog.loading(), " ", Time.get_ticks_msec() - started, " ms")
		await _shot("viewer-loading-" + theme, 2)
	await _wait(func() -> bool: return not big_session.ignore_rules_loading())
	print("CHECKED after ", Time.get_ticks_msec() - started, " ms")
	await _shot("viewer-checked-light")
	# Opened again: the last rules and counts at once, the load behind them.
	for theme: String in ["dark", "light"]:
		dialog.hide()
		Actions.run_action(StringName("view.theme_" + theme))
		await _wait(func() -> bool: return not big_session.has_ignore_rules())
		Actions.run_action(&"repo.ignore_rules")
		await get_tree().create_timer(0.25).timeout
		print("REOPENED ", theme, " loading ", dialog.loading(), " ", dialog.sources())
		await _shot("viewer-reopened-" + theme, 2)
	Actions.run_action(&"view.theme_dark")
	get_tree().quit(0)


static func _read(path: String) -> String:
	return FileAccess.get_file_as_string(path)


func _build_repo(repo: String, global_file: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, ".gitignore", "# Logs\n*.log\n!keep.log\n\n# Build output\n/build/\nunused/\n")
	_write(repo, "src/.gitignore", "*.tmp\n")
	_write(repo, "src/main.gd", "extends Node\n")
	_write(repo, "project.godot", "config_version=5\n")
	_write(repo, "tracked.log", "t\n")
	_git(repo, ["add", ".gitignore", "src", "project.godot"])
	_git(repo, ["add", "-f", "tracked.log"])
	_git(repo, ["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "commit", "-q", "-m", "Start"])
	# A tracked settings file, changed on branch `settings`, edited here.
	_write(repo, "config/local.json", "{\n  \"port\": 8080\n}\n")
	_git(repo, ["add", "config"])
	_git(repo, ["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "commit", "-q", "-m", "Add settings"])
	_git(repo, ["checkout", "-q", "-b", "settings"])
	_write(repo, "config/local.json", "{\n  \"port\": 9000\n}\n")
	_git(repo, ["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "commit", "-q", "-am", "Change the port"])
	_git(repo, ["checkout", "-q", "main"])
	_write(repo, "config/local.json", "{\n  \"port\": 3000\n}\n")
	var exclude: String = repo.path_join(".git/info/exclude")
	_write(repo, ".git/info/exclude", FileAccess.get_file_as_string(exclude) + "docs/drafts/\n")
	var handle: FileAccess = FileAccess.open(global_file, FileAccess.WRITE)
	handle.store_string("*.bak\n.DS_Store\n")
	handle.close()
	_git(repo, ["config", "--global", "core.excludesFile", global_file])
	for file: String in ["a.log", "server.log", "keep.log", "build/game.exe", "build/game.pck", "src/cache.tmp",
			"docs/drafts/plan.md", "scene.bak", "notes.txt"]:
		_write(repo, file, "x\n")
	for i: int in 6:
		_write(repo, "node_modules/pkg-%d/index.js" % i, "x\n")


## 200 folders of 150 ignored logs each, beside a file that keeps each
## folder from showing as one ignored entry.
func _build_big(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, ".gitignore", "# Logs\n*.log\n\n# Build output\n/build/\n")
	_git(repo, ["add", ".gitignore"])
	_git(repo, ["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "commit", "-q", "-m", "Start"])
	for folder: int in 200:
		var dir: String = repo.path_join("runs/%03d" % folder)
		DirAccess.make_dir_recursive_absolute(dir)
		_write(repo, "runs/%03d/notes.md" % folder, "x\n")
		for file: int in 150:
			var handle: FileAccess = FileAccess.open(dir.path_join("%03d.log" % file), FileAccess.WRITE)
			handle.store_string("x\n")
			handle.close()


func _write(repo: String, file: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join(file).get_base_dir())
	var handle: FileAccess = FileAccess.open(repo.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


static func _git(repo: String, args: PackedStringArray) -> void:
	OS.execute("git", PackedStringArray(["-C", repo]) + args)


func _right_click(at: Vector2) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	get_viewport().push_input(motion, true)
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.position = at
	click.button_index = MOUSE_BUTTON_RIGHT
	click.pressed = true
	get_viewport().push_input(click, true)
	click.pressed = false
	get_viewport().push_input(click, true)


func _wait(condition: Callable, timeout_ms: int = 30_000) -> bool:
	var deadline: int = Time.get_ticks_msec() + timeout_ms
	while Time.get_ticks_msec() < deadline:
		if condition.call():
			return true
		await get_tree().process_frame
	print("TIMEOUT at step ", _step + 1)
	return bool(condition.call())


## Saves `NN-<name>.png` after the frame settles.
func _shot(name_text: String, frames: int = 10) -> void:
	for frame: int in frames:
		await get_tree().process_frame
	RenderingServer.force_draw()
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, name_text])
	var error: Error = get_viewport().get_texture().get_image().save_png(path)
	print("SHOT ", path, " ", error)
