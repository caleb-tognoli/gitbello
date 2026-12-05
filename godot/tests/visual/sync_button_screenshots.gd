extends Node
## Capture of the Sync button and the commits to push and pull: Push with
## one outgoing commit, the ▾ menu, the busy state at two progress steps,
## Sync after a fetch finds an incoming commit, the branch list, the worktree
## chip's tooltip, the list of every worktree, the "No local changes"
## suggestion and Home; then Repository with its Fast-forward ▸ open (after
## `release` and the linked worktree's `feature/login` are made to track
## `origin/main` while only behind it), Worktree with its Sync ▸ open, and the
## toast after All 2 branches, dark and light, printing the menus' items.
## Pass
## --fixtures=<CLI fixture dir> --out=<directory>, with GITBELLO_CONFIG at a
## scratch config inside it, and launch windowed. It fetches `repo-8` from its
## local remote, adds branch `release` and fast-forwards branches there, and
## expects `repo-1` without changes (stash them first): throwaway CLI
## fixtures only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000


func _ready() -> void:
	var fixtures: String = ""
	var out: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--fixtures="):
			fixtures = arg.trim_prefix("--fixtures=").replace("\\", "/")
		elif arg.begins_with("--out="):
			out = arg.trim_prefix("--out=")
	var config: String = OS.get_environment("GITBELLO_CONFIG").replace("\\", "/")
	if fixtures.is_empty() or out.is_empty() or config.get_base_dir() != fixtures \
			or not FileAccess.file_exists(fixtures.path_join("global.gitconfig")):
		printerr("sync_button_screenshots: use CLI fixtures and a scratch config inside them")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(out)
	get_viewport().gui_embed_subwindows = true
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	Actions.run_action(&"view.theme_dark")
	var page: RepoTab = main.open_repo(fixtures.path_join("repo-8"))
	var session: RepoSession = page.session
	var view: WorktreeView = page.active_view()
	var button: BigButton = view.sync_button()
	if not await _wait(func() -> bool: return session.is_ready() and button.text == "Push"):
		return
	await _shot(out, "01-push")
	button.menu_requested.emit()
	await _shot(out, "02-menu")
	_close_menus(view)
	# What a push looks like on the button: the caption stays, git's progress
	# goes to the tooltip.
	var doing: String = tr("Pushing %s") % session.current_branch() + "…"
	button.set_busy(true, tr("Pushing") + "…", -1, doing)
	await _shot(out, "03-busy-start")
	button.set_busy(true, tr("Pushing") + "…", 45, doing + "\nWriting objects:  45% (3/7)")
	await _shot(out, "04-busy-writing")
	button.menu_requested.emit()
	await _shot(out, "05-busy-menu")
	_close_menus(view)
	button.set_busy(false, "", -1, "")
	# The remotes come with the refs, which can land after the status.
	if not await _wait(func() -> bool: return session.can_fetch()):
		return
	session.fetch()
	if not await _wait(func() -> bool: return button.text == "Sync" and button.counts().behind == 1):
		return
	await get_tree().create_timer(1.0).timeout
	await _shot(out, "06-sync")
	view.open_branches()
	await _shot(out, "07-branches")
	view.branch_popover().hide()
	var chip: WorktreeChip = page.strip().chips()[0]
	var tooltip: Control = chip._make_custom_tooltip(chip.tooltip_text)
	var holder: PanelContainer = PanelContainer.new()
	holder.theme_type_variation = &"TooltipPanel"
	holder.position = chip.global_position + Vector2(0.0, chip.size.y + 6.0)
	holder.add_child(tooltip)
	add_child(holder)
	holder.reset_size()
	await _shot(out, "08-chip-tooltip")
	holder.queue_free()
	page.strip().list_button().pressed.emit()
	await _shot(out, "09-worktree-list")
	page.strip().all_list().hide()
	Actions.run_action(&"view.theme_light")
	await _shot(out, "10-sync-light")
	Actions.run_action(&"view.theme_dark")
	var clean: RepoTab = main.open_repo(fixtures.path_join("repo-1"))
	var clean_sync: BigButton = clean.active_view().sync_button()
	if not await _wait(func() -> bool: return clean.session.is_ready() and clean.session.change_count() == 0 \
			and clean_sync.text == "Push"):
		return
	clean.show_view(WorktreeView.View.CHANGES)
	await _shot(out, "11-no-changes")
	Actions.run_action(&"home.open")
	await _shot(out, "12-home")
	# Fast-forward branches: `release` (checked out nowhere) and the linked
	# worktree's `feature/login`, both only behind origin/main.
	var repo_8: String = fixtures.path_join("repo-8")
	_git(repo_8, ["branch", "--quiet", "release", "origin/main~1"])
	_git(repo_8, ["branch", "--quiet", "-u", "origin/main", "release"])
	_git(repo_8, ["branch", "--quiet", "-u", "origin/main", "feature/login"])
	page = main.open_repo(repo_8)
	session.refresh()
	if not await _wait(func() -> bool: return session.fast_forward_candidates().size() == 2):
		return
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		for frame: int in 10:
			await get_tree().process_frame
		var bar: AppMenuBar = main.menu_bar()
		for shown: Array in [["Repository", 140, "Fast-forward", "13-fast-forward-menu", "14-fast-forward-menu-light"],
				["Worktree", 228, "Sync", "15-worktree-sync-menu", "16-worktree-sync-menu-light"]]:
			var title: String = String(shown[0])
			for label: String in bar.labels(title):
				print("MENU ", title, ": ", label)
			var menu: ActionMenu = bar.menu(title)
			menu.popup(Rect2i(Vector2i(bar.get_screen_position()) + Vector2i(int(shown[1]), int(bar.size.y)),
					Vector2i.ZERO))
			await get_tree().process_frame
			# The submenu's row highlighted and the submenu open beside it (rows
			# are 24 px, a separator 4 px).
			var row_top: int = 4
			for i: int in menu.item_count:
				if menu.get_item_text(i) == String(shown[2]):
					menu.set_focused_item(i)
					break
				row_top += 4 if menu.is_item_separator(i) else 24
			var sub: ActionMenu = menu.submenu(String(shown[2]))
			sub.popup(Rect2i(menu.position + Vector2i(menu.size.x - 4, row_top - 4), Vector2i.ZERO))
			await _shot(out, String(shown[3]) if theme == "dark" else String(shown[4]))
			print("SUBMENU ", shown[2], " open=", sub.visible, ": ", sub.labels(true))
			sub.hide()
			menu.hide()
	Actions.run_action(&"view.theme_dark")
	Actions.run_action(&"sync.fast_forward_branches")
	if not await _wait(func() -> bool: return main.toasts().toast_texts().size() > 0 \
			and session.fast_forward_candidates().is_empty()):
		return
	print("TOAST ", main.toasts().toast_texts(), " ", main.toasts().fix_labels())
	await _shot(out, "17-fast-forwarded")
	Actions.run_action(&"view.theme_light")
	await _shot(out, "18-fast-forwarded-light")
	Actions.run_action(&"view.theme_dark")
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


func _close_menus(view: WorktreeView) -> void:
	for child: Node in view.get_children():
		if child is PopupMenu:
			(child as PopupMenu).hide()


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("sync_button_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _shot(out: String, file_name: String) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var path: String = out.path_join(file_name + ".png")
	get_viewport().get_texture().get_image().save_png(path)
	print("SHOT ", path)
