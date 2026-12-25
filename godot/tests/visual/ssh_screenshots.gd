extends Node
## Repositories on SSH hosts (docs/SSH.md) in the real app through the
## stand-in hosts (`*.standin`), one numbered screenshot per step, dark then
## light, each with a 2x crop of what it is about: Home with SSH rows (host
## chips, `user@host:/path`, offline.standin's "Can't reach" with Retry,
## changed.standin's "Host key changed"); Open on SSH host…: the Host field's
## suggestions, the Path field's folders, the check finding the repository,
## newkey.standin's unknown key with Trust; the tab with its host chip and
## its card's "SSH host" (drawn in); the Worktree menu with what an SSH tab
## greys ("On an SSH host"; other actions' reasons printed); a line typed in
## the Changes diff (2x crop with its dot), the disconnected strip with the
## host down and more typed meanwhile (Save's reason printed), the same menu
## greyed "Disconnected from <host>", and the file saved once the host is
## back, then undone; Worktree setup…'s form, New worktree with its folder
## on the host and Run setup, then the toasts of a setup
## that fails on the host and of one whose connection drops; the host's files read there: an untracked file's diff,
## an image's (both sides), the Markdown preview with a picture, Search's
## results, its Replace row and Replace all's toast (undone) and the Blame of
## the working copy; the Ignore dialog's Where with the host's name, a rule
## added there and the Ignore rules window on the host's own file (undone);
## Activity's rows; then the linked worktree: its stack bar (`main › feat-a › topic`) and
## the resolver of a merge stopped on a conflict, before and after a block
## choice (it merges in the worktree and aborts after). Menus and the card
## are drawn in and their items printed, and every error a toast would show.
## Builds its own repository in `--work`: an empty throwaway folder only,
## with `GITBELLO_CONFIG` set to a scratch file (it adds the repository to
## the library and saves the theme).
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const AUTHOR: PackedStringArray = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"]

var _main: Main
var _page: RepoTab
var _work: String = ""
var _out: String = ""
var _step: int = 0
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	# Every frame draws, so a shot's `frame_post_draw` comes when nothing moves.
	OS.low_processor_usage_mode = false
	_run.call_deferred()


# Every error a toast would show, printed, so a shot's toast can be traced.
func _print_git_error(repo_path: String, error: Dictionary) -> void:
	print("  git error: %s · %s · git %s · %s" % [repo_path, error.get("kind", ""), error.get("command", ""), error.get("message", "")])


func _run() -> void:
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--work="):
			_work = arg.trim_prefix("--work=")
	if _out.is_empty() or _work.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("ssh_screenshots: needs --work, --out and GITBELLO_CONFIG")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	Core.git_error.connect(_print_git_error)
	Core.enable_ssh_stand_in()
	var repo: String = _work.path_join("app")
	_build_repo(repo)
	var on_box: String = "ssh://box.standin" + _host_path(repo)
	for url: String in [on_box, "ssh://offline.standin" + _host_path(repo), "ssh://changed.standin" + _host_path(repo)]:
		Core.library_add(url)
	Core.library_add(repo)
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 800)
	for theme: String in ["dark", "light"]:
		await _walk(theme, repo, on_box)
	get_tree().quit(0)


func _walk(theme: String, repo: String, on_box: String) -> void:
	Actions.run_action(StringName("view.theme_" + theme))
	while _main.tab_count() > 0:
		_main.close_tab(0)
	_main.open_home()
	await _frames(10)

	# Home: the SSH rows with their chips and states.
	var home: Home = _main.home()
	home.on_shown()
	await _until(func() -> bool:
		var down: Control = home.row_for("ssh://offline.standin" + _host_path(repo))
		var changed: Control = home.row_for("ssh://changed.standin" + _host_path(repo))
		var box: Control = home.row_for(on_box)
		return down != null and changed != null and box != null \
				and down.find_child("Connect", true, false) != null \
				and changed.find_child("Connect", true, false) != null \
				and box.find_child("Branch", true, false) != null, 20.0)
	var rows: Rect2 = Rect2()
	for path: String in home.listed():
		var row: Control = home.row_for(path)
		if row != null:
			rows = rows.merge(row.get_global_rect()) if rows.has_area() else row.get_global_rect()
			print("  row %s · %s" % [path, row.tooltip_text.replace("\n", " · ")])
			var label: Label = row.find_child("Connect", true, false) as Label
			if label != null:
				print("    %s · tooltip: %s" % [label.text, label.tooltip_text.replace("\n", " · ")])
	await _shot(theme + "-home", rows.grow(6))

	# Open on SSH host…: suggestions, folders, the check, an unknown key.
	var form: SshOpenForm = _main.library_ops().ssh_form()
	Actions.run_action(&"repo.open_ssh")
	await _frames(4)
	form.type_into("host", "stand")
	await _shot_window(form.form(), theme + "-form-hosts", "hosts: %s" % str(form.completion().tokens()))
	form.type_into("host", "box.standin")
	form.type_into("path", _host_path(_work) + "/")
	form.list_now()
	await _until(func() -> bool: return not form.completion().rows().is_empty(), 15.0)
	await _shot_window(form.form(), theme + "-form-folders", "folders: %s" % str(form.completion().tokens()))
	form.type_into("path", _host_path(repo.path_join("src")))
	form.completion().hide()
	form.check_now()
	await _until(func() -> bool: return form.status_text().begins_with("Repository"), 15.0)
	await _shot_window(form.form(), theme + "-form-checked", form.status_text())
	form.type_into("host", "newkey.standin")
	form.completion().hide()
	form.check_now()
	await _until(func() -> bool: return form.status_text().begins_with("Unknown host key"), 15.0)
	await _shot_window(form.form(), theme + "-form-unknown-key", "%s · Trust shown: %s" % [form.status_text(),
			form.trust_button().visible])
	form.form().hide()

	# The tab: its host chip and its card.
	_page = _main.open_repo(on_box)
	await _until(func() -> bool: return _page.worktrees().size() >= 2 and _page.session.is_ready(), 20.0)
	for wt: Dictionary in _page.worktrees():
		_page.strip().set_pinned(String(wt["path"]), true)
	await _frames(20)
	var tabs: RepoTabBar = _main.tab_bar()
	var tab: Rect2 = tabs.get_tab_rect(tabs.current_tab)
	tab.position += tabs.get_global_rect().position
	await _shot(theme + "-tab", tab.grow(8))
	var card: RepoTabCard = tabs.card_for.call(tabs.current_tab) as RepoTabCard
	var panel: PanelContainer = PanelContainer.new()
	panel.theme_type_variation = &"TooltipPanel"
	panel.top_level = true
	panel.add_child(card)
	_main.add_child(panel)
	panel.position = tab.position + Vector2(16, tab.size.y + 4)
	await _frames(6)
	print("  card: %s" % str(card.texts()))
	await _shot(theme + "-tab-card", Rect2(tab.position, Vector2(maxf(tab.size.x, panel.size.x) + 32, tab.size.y + panel.size.y + 12)))
	panel.queue_free()

	# The Worktree menu: what needs the folder here is greyed.
	for id: StringName in [&"repo.show_in_file_manager", &"worktree.show_in_file_manager", &"tab.show_in_file_manager",
			&"worktree.setup", &"diff.open_file", &"changes.save_file", &"changes.ignore", &"repo.open_terminal"]:
		print("  %s: %s" % [id, Actions.disabled_reason(id) if not Actions.is_enabled(id) else "enabled"])
	await _bar_menu(theme + "-worktree-menu", "Worktree")

	await _typing(theme, repo)
	await _setup(theme)
	await _host_files(theme, repo)
	await _ignore(theme, repo)

	# Activity: the SSH rows with their chips, the unreachable ones saying so.
	_main.open_page(&"activity")
	var activity: ActivityPage = _main.activity()
	await _frames(10)
	await _until(func() -> bool: return not activity.loading().is_loading(), 20.0)
	await _frames(30)
	await _shot(theme + "-activity", Rect2())
	var pages: Array[Control] = [activity]
	_main.close_tabs(pages)

	await _linked_worktree(theme, "ssh://box.standin" + _host_path(_work.path_join("app-topic")))


## A line typed in the Changes diff, the host going down with it unsaved
## (typing goes on, Save waits), then the host back, a save and its undo.
func _typing(theme: String, repo: String) -> void:
	_page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = _page.changes()
	if not await _select(changes, "README.md"):
		return
	var file: String = repo.path_join("README.md")
	var before: String = FileAccess.get_file_as_string(file)
	await _until(func() -> bool: return bool(_page.session.draft_status().get("ready", false)) \
			and changes.diff_view().editor.editable(), 15.0)
	await _frames(10)
	print("  path tooltip: %s" % changes.diff_panel().path_tooltip().replace("\n", " · "))
	_click_at(changes.diff_view(), 2, "Runs on the build box, over SSH.".length())
	_type(" Typed here.")
	await _until(func() -> bool: return changes.unsaved().has_any(), 10.0)
	await _shot(theme + "-diff-typed", changes.diff_panel().get_global_rect())

	Core.set_ssh_stand_in_down("box.standin", true)
	_page.session.refresh()
	var bar: DisconnectedBar = _page.disconnected_bar()
	await _until(func() -> bool: return bar.visible, 20.0)
	_type(" And offline.")
	await _frames(10)
	print("  strip: %s · Save: %s · unsaved: %s" % [bar.text(), Actions.disabled_reason(&"changes.save_file"),
			changes.unsaved().has_any()])
	await _shot(theme + "-disconnected", bar.get_global_rect().merge(changes.diff_panel().get_global_rect()))
	await _chip_menu(theme + "-disconnected-menu")
	_page.close_menu()
	Core.set_ssh_stand_in_down("box.standin", false)
	bar.retry()
	await _until(func() -> bool: return not bar.visible and Actions.is_enabled(&"changes.save_file"), 20.0)
	Actions.run_action(&"changes.save_file")
	await _until(func() -> bool: return not changes.unsaved().has_any(), 20.0)
	await _until_file(file, func(text: String) -> bool: return text != before)
	print("  saved: %s" % FileAccess.get_file_as_string(file).c_escape())
	await _shot(theme + "-saved", changes.diff_panel().get_global_rect())
	await _until(func() -> bool: return Actions.is_enabled(&"edit.undo"), 10.0)
	Actions.run_action(&"edit.undo")
	await _until_file(file, func(text: String) -> bool: return text == before)
	print("  undone: %s" % (FileAccess.get_file_as_string(file) == before))
	# The undo keeps the typed text, unsaved again: let it go.
	await _until(func() -> bool: return changes.unsaved().has_any(), 10.0)
	changes.session.discard_drafts(changes.unsaved().paths())
	await _until(func() -> bool: return not changes.unsaved().has_any(), 10.0)
	_main.toasts().close_all()
	await _frames(20)


## Worktree setup… on the host, then a setup that fails there and one whose
## connection drops while it runs, each with its toast.
func _setup(theme: String) -> void:
	var ops: RepoOps = _page.ops()
	var toasts: Toasts = _main.toasts()
	var path: String = String(_page.worktrees()[1]["path"])
	_page.session.set_worktree_setup(PackedStringArray([".env*"]), "npm ci")
	Actions.run_action(&"worktree.setup")
	await _shot_window(ops.form(), theme + "-setup-form", "setup: %s" % _page.session.worktree_setup())
	ops.form().hide()
	Actions.run_action(&"task.new")
	var name_line: LineEdit = ops.form().field("name") as LineEdit
	name_line.text = "login-page"
	name_line.text_changed.emit(name_line.text)
	await _shot_window(ops.form(), theme + "-new-worktree", "new worktree: %s" % ops.form().values())
	ops.form().hide()
	_page.session.set_worktree_setup(PackedStringArray([".env*"]), "npm-not-there ci")
	ops.run_setup(path)
	await _until(func() -> bool: return "Run again" in toasts.fix_labels(), 20.0)
	await _shot_toasts(theme + "-setup-failed")
	_page.session.set_worktree_setup(PackedStringArray(), "sleep 60")
	ops.run_setup(path)
	await _until(func() -> bool: return _page.session.worktree_setup_running(path), 10.0)
	await get_tree().create_timer(2.0).timeout
	Core.set_ssh_stand_in_down("box.standin", true)
	await _until(func() -> bool: return "Run again" in toasts.fix_labels(), 20.0)
	await _shot_toasts(theme + "-setup-disconnected")
	Core.set_ssh_stand_in_down("box.standin", false)
	_page.disconnected_bar().retry()
	await _until(func() -> bool: return not _page.disconnected_bar().visible, 20.0)
	_page.session.set_worktree_setup(PackedStringArray(), "")
	toasts.close_all()
	await _frames(20)


## The window with its toasts (printed), and a 2x crop of them.
func _shot_toasts(step: String) -> void:
	await _frames(40)
	var toasts: Toasts = _main.toasts()
	print("  toasts: %s · %s · fixes %s" % [toasts.toast_texts(), toasts.toast_messages(), toasts.fix_labels()])
	var crop: Rect2 = Rect2()
	for child: Node in toasts.find_children("*", "PanelContainer", true, false):
		var rect: Rect2 = (child as Control).get_global_rect()
		crop = crop.merge(rect) if crop.has_area() else rect
	await _shot(step, crop.grow(8))


## The Ignore dialog on notes.txt with the host's own file (info/exclude)
## chosen under Where, then the Ignore rules window on that file; the rule is
## undone after.
func _ignore(theme: String, repo: String) -> void:
	var changes: ChangesView = _page.changes()
	if not await _select(changes, "notes.txt"):
		return
	var ops: IgnoreOps = changes.ignore_ops()
	Actions.run_action(&"changes.ignore")
	await _until(func() -> bool: return ops.form().visible, 10.0)
	var where: OptionButton = ops.form().field("where") as OptionButton
	where.select(IgnoreOps.LOCAL)
	where.item_selected.emit(IgnoreOps.LOCAL)
	await _until(func() -> bool: return not ops.preview().is_empty(), 15.0)
	var choices: PackedStringArray = []
	for i: int in where.item_count:
		choices.append(where.get_item_text(i))
	await _shot_window(ops.form(), theme + "-ignore-where", "where: %s" % ", ".join(choices))
	ops.form().submit()
	var exclude: String = repo.path_join(".git/info/exclude")
	await _until_file(exclude, func(text: String) -> bool: return text.contains("notes.txt"))
	ops.form().hide()

	Actions.run_action(&"repo.ignore_rules")
	var dialog: IgnoreRulesDialog = _main.ignore_rules_dialog()
	await _until(func() -> bool: return dialog.sources().size() >= 3 and not dialog.loading(), 20.0)
	dialog.select_source(1)
	await _frames(20)
	for i: int in dialog.sources().size():
		print("  source %s · %s" % [dialog.sources()[i], dialog.chip(i).tooltip_text.replace("\n", " · ")])
	await _shot_window(dialog, theme + "-ignore-rules", "lines: %s" % str(dialog.lines()))
	dialog.hide()
	await _until(func() -> bool: return Actions.is_enabled(&"edit.undo"), 10.0)
	Actions.run_action(&"edit.undo")
	await _until_file(exclude, func(text: String) -> bool: return not text.contains("notes.txt"))
	print("  rule undone: %s" % not FileAccess.get_file_as_string(exclude).contains("notes.txt"))
	_main.toasts().close_all()


## The host's files read in the tab: an untracked diff, an image's sides, the
## Markdown preview with its picture, Search and the Blame.
func _host_files(theme: String, repo: String) -> void:
	var changes: ChangesView = _page.changes()
	var panel: DiffPanel = changes.diff_panel()
	if await _select(changes, "notes.txt"):
		await _until(func() -> bool: return panel.view().row_count() > 0, 15.0)
		print("  untracked rows: %d" % panel.view().row_count())
		await _shot(theme + "-untracked-diff", panel.get_global_rect())
	if await _select(changes, "art/icon.png"):
		var images: ImageDiffView = panel.image_view()
		await _until(func() -> bool: return images.texture(ImageDiffView.OLD) != null \
				and images.texture(ImageDiffView.NEW) != null, 15.0)
		print("  image sides: old %s · new %s" % [images.texture(ImageDiffView.OLD) != null,
				images.texture(ImageDiffView.NEW) != null])
		await _shot(theme + "-image-diff", panel.get_global_rect())
	Core.set_diff_mode("markdown", "unified")
	if await _select(changes, "docs/guide.md"):
		panel.choose_mode("preview")
		var preview: MarkdownDiffView = panel.markdown_view()
		# The picture is read on the host after the text: wait until it draws.
		await _until(func() -> bool:
			for block: int in preview.block_count():
				if preview.block_picture_count(block) > 0:
					return true
			return false, 15.0)
		await _frames(20)
		var pictures: Array[int] = []
		for block: int in preview.block_count():
			pictures.append(preview.block_picture_count(block))
		print("  preview blocks: %d · pictures per block: %s" % [preview.block_count(), str(pictures)])
		await _shot(theme + "-markdown-preview", panel.get_global_rect())
		panel.choose_mode("unified")

	# Search, reading the host's files.
	var worktree: WorktreeView = _page.active_view()
	var search: SearchView = worktree.search()
	Actions.run_action(&"search.open")
	search.field().set_text("build box")
	search.run_now()
	await _until(func() -> bool: return String(search.info().get("state", "")) in ["done", "error"], 20.0)
	await _until(func() -> bool:
		return String(_page.session.repo_search_preview_info().get("state", "")) not in ["", "loading"], 15.0)
	await _frames(20)
	print("  search: %s" % str(search.info()))
	await _shot(theme + "-search", Rect2())

	# Replace: the replacements beside their matches, Replace all, undone.
	var notes: String = repo.path_join("notes.txt")
	Actions.run_action(&"search.replace")
	search.replace_field().set_text("build server")
	await _frames(30)
	search.preview().invalidate()
	await _shot(theme + "-replace", Rect2(search.field().get_global_rect().position, Vector2(420, 220)))
	Actions.run_action(&"search.replace_all")
	await _until(func() -> bool: return _main.toasts().toast_count() > 0, 20.0)
	await _frames(20)
	print("  replaced: %s · %s" % [_main.toasts().toast_texts(), FileAccess.get_file_as_string(notes).strip_edges()])
	await _shot(theme + "-replace-all", Rect2())
	search.undo_replace()
	await _until_file(notes, func(text: String) -> bool: return text.contains("build box"))
	print("  replace undone: %s" % FileAccess.get_file_as_string(notes).strip_edges())
	_main.toasts().close_all()

	# The Blame of the working copy (its uncommitted line first).
	worktree.open_file_history("README.md")
	var view: FileView = worktree.file_view()
	await _until(func() -> bool:
		var info: Dictionary = _page.session.blame_info()
		return bool(info.get("open", false)) and String(info.get("state", "")) == "done" \
				and view.blame_view().visible and view.blame_view().row_count() == int(info["lines"]), 20.0)
	await _frames(20)
	print("  blame: %s" % str(_page.session.blame_info()))
	await _shot(theme + "-blame", view.get_global_rect())
	_page.show_view(WorktreeView.View.CHANGES)


## The linked worktree on `topic`: the stack bar, then a merge of main
## stopped on conflict.txt in the resolver, before and after Use ours.
func _linked_worktree(theme: String, url: String) -> void:
	_page = _main.open_repo(url)
	await _until(func() -> bool: return _page.session != null and _page.session.is_ready() \
			and Paths.same(_page.active_view().worktree_path(), url), 20.0)
	_page.show_view(WorktreeView.View.HISTORY)
	var bar: StackBar = _page.active_view().stack_bar()
	await _until(func() -> bool: return bar.bar_shown() and bar.chips().size() >= 3, 20.0)
	await _until(func() -> bool: return _page.history().commit_list().row_count() > 2, 15.0)
	await _until(func() -> bool: return not String(_page.session.commit_info().get("oid", "")).is_empty() \
			and not _page.history().details().loading_indicator().is_loading(), 15.0)
	await _frames(30)
	print("  stack: %s" % str(bar.chips().map(func(chip: StackChip) -> String: return chip.branch_name())))
	await _shot(theme + "-stack-bar", bar.get_global_rect().grow_individual(0, 40, 0, 60))

	var topic: String = _work.path_join("app-topic")
	print("  merge: %s" % _git(topic, AUTHOR + PackedStringArray(["merge", "--no-edit", "main"])))
	_page.session.refresh()
	_page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = _page.changes()
	await _until(func() -> bool: return _page.session.change_index("conflict.txt") >= 0, 20.0)
	if await _select(changes, "conflict.txt"):
		await _until(func() -> bool: return changes.has_conflict_blocks(), 15.0)
		await _frames(20)
		await _shot(theme + "-resolver", changes.diff_panel().get_global_rect())
		changes.resolve_block(0, "ours")
		# The choice is written on the host, then the list reads it back.
		await _until_file(topic.path_join("conflict.txt"), func(text: String) -> bool:
			return not text.contains("<<<<<<<") and _git(topic, ["ls-files", "-u"]).is_empty())
		_page.session.refresh()
		await _until(func() -> bool: return _page.session.change_index("conflict.txt") < 0, 20.0)
		await _frames(60)
		print("  after the choice: %s · unmerged: [%s] · status: %s" % [
				FileAccess.get_file_as_string(topic.path_join("conflict.txt")).strip_edges(),
				_git(topic, ["ls-files", "-u"]), _git(topic, ["status", "--short"])])
		await _shot(theme + "-resolver-block-chosen", changes.diff_panel().get_global_rect())
	_git(topic, ["merge", "--abort"])
	_page.session.refresh()
	await _frames(10)


## Selects `path` in the Changes list and waits for its diff to load.
func _select(changes: ChangesView, path: String) -> bool:
	# A lambda captures locals by value: the row comes back in an array.
	var found: Array[int] = [-1]
	await _until(func() -> bool:
		for row: int in changes.list().row_count():
			if changes.list().path_at(row) == path:
				found[0] = row
		return found[0] >= 0, 15.0)
	var index: int = found[0]
	if index < 0:
		printerr("ssh_screenshots: %s is not in Changes" % path)
		return false
	changes.list().select_only(index)
	await _until(func() -> bool:
		var info: Dictionary = _page.session.diff_info()
		return String(info.get("path", "")) == path and String(info.get("state", "")) == "ready", 20.0)
	return true


## Menu bar menu `title`, drawn into the shot, its items printed.
func _bar_menu(step: String, title: String) -> void:
	var bar: AppMenuBar = _main.menu_bar()
	var popup: ActionMenu = bar.menu(title)
	bar.labels(title)
	var index: int = 0
	for i: int in bar.get_menu_count():
		if String(AppMenuBar.MENUS[i][0]) == title:
			index = i
	var at: Vector2 = Vector2(8 + 60 * index, bar.size.y)
	popup.popup(Rect2i(Vector2i(bar.get_screen_position()) + Vector2i(at), Vector2i.ZERO))
	await _shot_menu(step, popup, at)
	popup.hide()


## A worktree chip's menu, drawn into the shot, its items printed.
func _chip_menu(step: String) -> void:
	var chips: Array = _page.strip().chips()
	if chips.is_empty():
		printerr("ssh_screenshots: %s: no chips" % step)
		return
	var chip: WorktreeChip = chips[chips.size() - 1] as WorktreeChip
	var at: Vector2 = chip.get_global_rect().position + Vector2(0, chip.size.y)
	_page.strip().worktree_menu_requested.emit(chip.worktree, at)
	await _shot_menu(step, _page.context_menu() as ActionMenu, at)


## `repo` with a few commits; a stack `feat-a` › `topic` (topic's parent
## feat-a), topic checked out in a linked worktree `app-topic` and changing
## conflict.txt as main does; a folder `src`; and uncommitted changes:
## README.md, an image, a Markdown guide with a picture, an untracked note.
func _build_repo(repo: String) -> void:
	for folder: String in ["src", "art", "docs"]:
		DirAccess.make_dir_recursive_absolute(repo.path_join(folder))
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, "README.md", "# App\n\nRuns on the build box.\n")
	_write(repo, "src/main.c", "int main(void) { return 0; }\n")
	_write(repo, "conflict.txt", "speed = 1\n")
	_write(repo, "docs/guide.md", "# Guide\n\nBuild it on the box.\n")
	_png(repo.path_join("art/icon.png"), Color(0.25, 0.5, 0.9))
	_png(repo.path_join("docs/logo.png"), Color(0.9, 0.55, 0.2))
	_git(repo, ["add", "-A"])
	_git(repo, AUTHOR + PackedStringArray(["commit", "-q", "-m", "Initial commit"]))
	_git(repo, ["checkout", "-q", "-b", "feat-a"])
	_write(repo, "src/a.c", "int a(void) { return 1; }\n")
	_git(repo, ["add", "-A"])
	_git(repo, AUTHOR + PackedStringArray(["commit", "-q", "-m", "Add a"]))
	_git(repo, ["checkout", "-q", "-b", "topic"])
	_write(repo, "conflict.txt", "speed = 2\n")
	_git(repo, ["add", "-A"])
	_git(repo, AUTHOR + PackedStringArray(["commit", "-q", "-m", "Go faster"]))
	_git(repo, ["config", "branch.topic.gitbelloParent", "feat-a"])
	_git(repo, ["config", "branch.topic.gitbelloParentTip", _git(repo, ["rev-parse", "feat-a"])])
	_git(repo, ["checkout", "-q", "main"])
	_write(repo, "conflict.txt", "speed = 3\n")
	_git(repo, ["add", "-A"])
	_git(repo, AUTHOR + PackedStringArray(["commit", "-q", "-m", "Go even faster"]))
	_git(repo, ["worktree", "add", "-q", "../app-topic", "topic"])
	_write(repo, "README.md", "# App\n\nRuns on the build box, over SSH.\n")
	_write(repo, "notes.txt", "Ask about the build box's disk.\n")
	_write(repo, "docs/guide.md", "# Guide\n\nBuild it on the box, over SSH.\n\n![Logo](logo.png)\n")
	_png(repo.path_join("art/icon.png"), Color(0.2, 0.75, 0.45))
	print("work: ", repo)


## A 48 × 48 PNG of one colour with a lighter square in it.
static func _png(path: String, color: Color) -> void:
	var image: Image = Image.create_empty(48, 48, false, Image.FORMAT_RGBA8)
	image.fill(color)
	image.fill_rect(Rect2i(12, 12, 24, 24), color.lightened(0.5))
	image.save_png(path)


## `path` as the stand-in's host sees it: Git Bash's `/c/…` on Windows.
static func _host_path(path: String) -> String:
	var slashed: String = path.replace("\\", "/")
	if slashed.length() > 1 and slashed[1] == ":":
		return "/" + slashed[0].to_lower() + slashed.substr(2)
	return slashed


func _write(dir: String, file: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(dir.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


static func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


## The window as `NN-step.png`, and `crop` of it at 2x as `NN-step-2x.png`
## (none for an empty rect).
func _shot(step: String, crop: Rect2) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_save(root.get_texture().get_image(), step, crop)


func _save(image: Image, step: String, crop: Rect2) -> void:
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	print("SHOT ", path)
	var area: Rect2i = Rect2i(crop).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if area.has_area():
		var part: Image = image.get_region(area)
		part.resize(area.size.x * 2, area.size.y * 2, Image.INTERPOLATE_NEAREST)
		part.save_png(_out.path_join("%02d-%s-2x.png" % [_step, step]))


## The window with `popup` drawn in at `anchor`, its items printed, and a
## 2x crop of the menu.
func _shot_menu(step: String, popup: ActionMenu, anchor: Vector2) -> void:
	await _frames(20)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	var crop: Rect2 = Rect2()
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		var where: Vector2i = Vector2i(anchor)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - menu.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), where)
		crop = Rect2(where, menu.get_size())
	else:
		printerr("ssh_screenshots: %s: the menu did not open" % step)
	_save(image, step, crop)
	if popup != null:
		_print_items(popup, "  ")


## A menu's items with why greyed ones are, submenus indented under theirs.
func _print_items(popup: PopupMenu, indent: String) -> void:
	for i: int in popup.item_count:
		var line: String = "──" if popup.is_item_separator(i) else popup.get_item_text(i)
		if popup.is_item_disabled(i):
			line += "  (disabled: %s)" % popup.get_item_tooltip(i)
		print(indent, line)
		var sub: PopupMenu = popup.get_item_submenu_node(i)
		if sub != null:
			_print_items(sub, indent + "    ")


## Clicks before column `column` of the new side's line `line` (from 0) in `diff`.
func _click_at(diff: DiffView, line: int, column: int) -> void:
	var side: int = diff.edit_side()
	for row: int in diff.row_count():
		if diff.editable_line(row) != line:
			continue
		var at: Vector2 = Vector2(diff._text_left(side) + column * diff._char_width + 1.0,
				(row + 0.5) * diff.row_height() - diff.scroll_offset())
		for pressed: bool in [true, false]:
			var event: InputEventMouseButton = InputEventMouseButton.new()
			event.button_index = MOUSE_BUTTON_LEFT
			event.pressed = pressed
			event.position = at
			event.button_mask = MOUSE_BUTTON_MASK_LEFT if pressed else 0
			diff._gui_input(event)
		return
	printerr("ssh_screenshots: line %d is not in the diff" % line)


func _type(text: String) -> void:
	for ch: String in text:
		var event: InputEventKey = InputEventKey.new()
		event.pressed = true
		event.unicode = ch.unicode_at(0)
		event.keycode = OS.find_keycode_from_string(ch.to_upper()) if ch != " " else KEY_SPACE
		get_viewport().push_input(event)


## A window of its own (a form, a dialog) and a 2x copy of it.
func _shot_window(window: Window, step: String, note: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	var image: Image = window.get_texture().get_image()
	_save(image, step, Rect2(Vector2.ZERO, image.get_size()))
	print("  ", note)
	if window is FormDialog:
		print("  error: ", (window as FormDialog).error_text())


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame


## Waits until `condition` takes the text of the file at `path`, read twice a
## second: read each frame, it would be open whenever the stand-in replaces it.
func _until_file(path: String, condition: Callable) -> void:
	for attempt: int in 40:
		if bool(condition.call(FileAccess.get_file_as_string(path))):
			return
		await get_tree().create_timer(0.5).timeout
	printerr("ssh_screenshots: %s never got the text waited for" % path)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
