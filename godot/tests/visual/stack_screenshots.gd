extends Node
## The stack bar (docs/STACKS.md) in numbered shots, each
## with a 2x crop of the bar: `main › ada/session-store ›
## ada/login-form-validation › +1 › ada/remember-the-last-user` over History
## and over Changes; the cards of a chip, the fork's `+1` and the base
## (drawn in); a chip's menu with Stack ▸ open, the fork's menu, ⋯, Worktree →
## Stack ▸ and another branch's menu (Stack on… alone); Stack on…'s pick
## list; Restack's check dialog on the stack while it is up to date; the
## middle branch's amber mark once the bottom one moves on, with its card; ⋯
## with Restack greyed by local changes in the bottom branch's worktree and
## the check dialog naming them; the check dialog (a row per branch: commits,
## pushed, worktree), the undo strip after Restack, Push stack's confirmation
## (a force push, two publishes); the merge dialog's Move branches above with
## its rows (rebasing the bottom branch onto main, which moved); "… was
## merged" with Restack and ×, the check dialog with the merged branch leaving
## the stack and the undo strip with Delete; the minimum window width (the bar
## wraps). In a repository of its own, a Restack that stops on a conflict:
## "Runs here" while the branch is checked out nowhere, the check dialog's
## Stops at and after the conflict, the banner naming the Restack in the
## branch's worktree, and "Restack paused at feat-b" with Show in the other
## worktree. Then the bar, a card, the mark, the check dialog, the undo strip,
## the push confirmation, the merge box, the strip, the conflict, the banner
## and the note in the light theme. Each shot prints the chips (name,
## commits, marks) and the rows under them, menus their items with why greyed
## ones are, and dialogs their lines and button.
## Builds its repositories (each with a remote and its own identity) in
## `--work`: an empty throwaway folder only; launch with `GITBELLO_CONFIG` set
## to a scratch file (it quits without it). Commits, pushes, merges and
## restacks there.
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _main: Main
var _page: RepoTab
var _out: String = ""
var _step: int = 0
var _suffix: String = ""
## Where the next menu or card opens, in window coordinates.
var _anchor: Vector2 = Vector2.ZERO
## Printed with the next shot (a dialog's lines).
var _lines: PackedStringArray = PackedStringArray()
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
	if _out.is_empty() or work.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("stack_screenshots: needs --work, --out and GITBELLO_CONFIG")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	for theme: String in ["dark", "light"]:
		_suffix = "" if theme == "dark" else "-light"
		root.size = Vector2i(1280, 760)
		Actions.run_action(&"view.theme_" + theme)
		await _walk(work.path_join(theme), theme == "light")
		while _main.tab_count() > 0:
			_main.close_tab(0)
		await _frames(4)
		await _paused(work.path_join(theme + "-paused"), theme == "light")
		while _main.tab_count() > 0:
			_main.close_tab(0)
		await _frames(4)
	get_tree().quit(0)


func _walk(dir: String, light: bool) -> void:
	_build_stack(dir)
	var repo: String = dir.path_join("app")
	var wt_a: String = dir.path_join("session-store")
	_page = _main.open_repo(repo)
	var session: RepoSession = _page.session
	var view: WorktreeView = _page.active_view()
	var bar: StackBar = view.stack_bar()
	_page.show_view(WorktreeView.View.HISTORY)
	await _until(func() -> bool: return bar.bar_shown() and bar.chips().size() == 5)
	await _until(func() -> bool: return _page.history().commit_list().row_count() > 3)
	await _frames(60)
	await _shot("bar-history")
	if not light:
		_page.show_view(WorktreeView.View.CHANGES)
		await _until(func() -> bool: return session.change_count() > 0)
		await _shot("bar-changes")
		_page.show_view(WorktreeView.View.HISTORY)
	await _card(bar.chips()[2], "card-chip")
	if not light:
		await _card(bar.chips()[3], "card-fork")
		await _card(bar.chips()[0], "card-base")

		# Menus.
		var chip: StackChip = bar.chips()[2]
		_anchor = _below(chip)
		chip.menu_requested.emit(chip.get_screen_position() + Vector2(0, chip.size.y))
		await _with_submenu("chip-menu", view.context_menu(), "Stack")
		var fork: StackChip = bar.chips()[3]
		_anchor = _below(fork)
		fork.menu_requested.emit(fork.get_screen_position() + Vector2(0, fork.size.y))
		await _with_submenu("fork-menu", view.context_menu(), "ada/passkey-login")
		_anchor = _below(bar.more_button())
		bar.more_button().pressed.emit()
		await _shot("more-menu", view.context_menu())
		view.context_menu().hide()
		var menu_bar: AppMenuBar = _main.menu_bar()
		var worktree_menu: ActionMenu = menu_bar.menu("Worktree")
		menu_bar.labels("Worktree")
		_anchor = Vector2(8 + 60 * 4, menu_bar.size.y)
		worktree_menu.popup(Rect2i(Vector2i(menu_bar.get_screen_position()) + Vector2i(_anchor), Vector2i.ZERO))
		await _with_submenu("worktree-menu", worktree_menu, "Stack")
		_anchor = _below(bar.chips()[0]) + Vector2(0, 40)
		view.show_ref_menu(view.branch_ref("other"), view.get_screen_position() + _anchor, true)
		await _shot("other-menu", view.context_menu())
		view.context_menu().hide()
		_anchor = view.branch_button().get_global_rect().position + Vector2(0, view.branch_button().size.y)
		view.open_stack_picker("other")
		await _shot("stack-on-picker", view.branch_popover())
		view.branch_popover().hide()
		await _frames(4)

	var top: String = "ada/remember-the-last-user"
	var flows: StackFlows = _page.ops().stack_flows()
	if not light:
		_page.ops().restack(top)
		await _until(func() -> bool: return flows.check_form.visible and not flows.check().is_empty())
		await _dialog("restack-up-to-date", flows.check_form, flows.dialog_lines())

	# The bottom branch moves on: the one on it is out of date.
	_commit(wt_a, "a3.txt", "a3\n", "Validate the session token")
	await _until(func() -> bool: return bar.chips().size() == 5 and bool(bar.chips()[2].texts()["out_of_date"]))
	await _shot("out-of-date")
	await _card(bar.chips()[2], "card-out-of-date")
	if not light:
		_write(wt_a, "a.txt", "an edit\n")
		session.refresh()
		await _until(func() -> bool: return not Actions.is_enabled(&"stack.restack"))
		_anchor = _below(bar.more_button())
		bar.more_button().pressed.emit()
		await _shot("restack-greyed", view.context_menu())
		view.context_menu().hide()
		_git(wt_a, ["checkout", "--", "a.txt"])
		# A worktree whose branch moves, with local changes: named in the check.
		_write(repo, "c.txt", "an edit
")
		session.refresh()
		_page.ops().restack(top)
		await _until(func() -> bool:
			return flows.check_form.visible and not flows.check().is_empty() and not bool(flows.check()["can_apply"]))
		await _dialog("restack-blocked", flows.check_form, flows.dialog_lines())
		_git(repo, ["checkout", "--", "c.txt"])
		session.refresh()

	# Restack: the check, then the undo strip.
	_page.ops().restack(top)
	await _until(func() -> bool:
		return flows.check_form.visible and not flows.check().is_empty() and bool(flows.check()["can_apply"]))
	await _dialog("restack-check", flows.check_form, flows.dialog_lines())
	flows.check_form.submit()
	await _until(func() -> bool:
		return not bar.undo_text().is_empty() and bar.chips().size() == 5 and not bool(bar.chips()[2].texts()["out_of_date"]))
	await _until(func() -> bool: return _page.history().commit_list().row_count() > 8)
	_main.toasts().close_all()
	await _shot("undo-strip")

	# Push stack: the rewritten pushed branch needs a force push.
	await _until(func() -> bool: return Actions.is_enabled(&"stack.push"))
	Actions.run_action(&"stack.push")
	await _until(func() -> bool: return flows.push_form.visible)
	await _dialog("push-confirm", flows.push_form, flows.push_lines() + PackedStringArray(["▾ " + ", ".join(
			flows.push_form.menu_labels())]))

	# main moves on: rebasing the bottom branch offers to move the others.
	var wt_main: String = dir.path_join("main")
	_git(repo, ["worktree", "add", "-q", wt_main, "main"])
	_commit(wt_main, "VERSION", "1.1\n", "Bump the version")
	_page.show_worktree(wt_a)
	await _until(func() -> bool: return _page.active_view().session.is_ready())
	var dialog: MergeDialog = _page.ops().merge_dialog()
	_page.ops().merge_into_current("refs/heads/main", "main")
	await _until(func() -> bool: return dialog.visible and dialog.strategy_enabled("rebase"))
	dialog.set_strategy("rebase")
	await _until(func() -> bool: return dialog.stack_lines().size() >= 3)
	await _dialog("merge-box", dialog, PackedStringArray([dialog.stack_box().text]) + dialog.stack_lines()
			+ PackedStringArray(["[%s]" % dialog.get_ok_button().text]))
	_page.show_worktree(repo)
	await _until(func() -> bool: return _page.active_view().session.is_ready())
	bar = _page.active_view().stack_bar()

	# The bottom branch merged into main (× on the undo strip first: it
	# takes the merged strip's place).
	bar.undo_close_button().pressed.emit()
	_git(wt_main, ["merge", "-q", "--no-ff", "-m", "Merge ada/session-store", "ada/session-store"])
	await _until(func() -> bool: return not bar.strip_text().is_empty())
	await _shot("merged-strip")
	if not light:
		flows = _page.ops().stack_flows()
		_page.ops().restack(top)
		await _until(func() -> bool:
			return flows.check_form.visible and not flows.check().is_empty() and bool(flows.check()["can_apply"]))
		await _dialog("restack-merged", flows.check_form, flows.dialog_lines())
		flows.check_form.submit()
		await _until(func() -> bool:
			return (bar.delete_button().visible and not bar.undo_text().is_empty()
					and not bar.chip_names().has("ada/session-store")))
		_main.toasts().close_all()
		await _shot("undo-strip-merged")
		# One more branch on top, at the minimum window width: the bar wraps.
		var tip: String = _out_of(repo, ["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "Add a remember-me box"])
		_git(repo, ["branch", "ada/remember-me-checkbox", tip])
		_git(repo, ["config", "branch.ada/remember-me-checkbox.gitbelloParent", "ada/remember-the-last-user"])
		_git(repo, ["config", "branch.ada/remember-me-checkbox.gitbelloParentTip", _out_of(repo, ["rev-parse", "HEAD"])])
		_main.toasts().close_all()
		await _until(func() -> bool: return bar.chip_names().has("ada/remember-me-checkbox"))
		root.size = Vector2i(_main.MIN_WINDOW_SIZE)
		await _frames(10)
		await _shot("narrow")
		root.size = Vector2i(1280, 760)
		await _frames(4)


## A Restack that stops on a conflict in feat-b's worktree: "Runs here"
## while feat-b is checked out nowhere, the check, the banner there and the
## note in the other worktree.
func _paused(dir: String, light: bool) -> void:
	var repo: String = dir.path_join("app")
	var wt_b: String = dir.path_join("feat-b")
	DirAccess.make_dir_recursive_absolute(repo)
	_init_repo(repo)
	_commit(repo, "config.toml", "timeout = 10\n", "Add the config")
	_git(repo, ["checkout", "-q", "-b", "feat-a"])
	_commit(repo, "auth.gd", "func check() -> bool:\n\treturn true\n", "Check the session")
	var a_tip: String = _out_of(repo, ["rev-parse", "HEAD"])
	_git(repo, ["checkout", "-q", "-b", "feat-b"])
	_commit(repo, "config.toml", "timeout = 30\n", "Raise the timeout")
	var b_tip: String = _out_of(repo, ["rev-parse", "HEAD"])
	_git(repo, ["checkout", "-q", "-b", "feat-c"])
	_commit(repo, "retry.gd", "const RETRIES: int = 3\n", "Retry a failed login")
	_git(repo, ["checkout", "-q", "feat-a"])
	for link: Array in [["feat-b", "feat-a", a_tip], ["feat-c", "feat-b", b_tip]]:
		_git(repo, ["config", "branch.%s.gitbelloParent" % link[0], link[1]])
		_git(repo, ["config", "branch.%s.gitbelloParentTip" % link[0], link[2]])
	_commit(repo, "config.toml", "timeout = 20\n", "Lower the timeout")
	_page = _main.open_repo(repo)
	var session: RepoSession = _page.session
	var flows: StackFlows = _page.ops().stack_flows()
	_page.show_view(WorktreeView.View.HISTORY)
	await _until(func() -> bool:
		var info: Dictionary = session.stack_info("feat-b")
		return not info.is_empty() and not bool(info["up_to_date"]))
	await _until(func() -> bool: return _page.history().commit_list().row_count() > 1)
	if not light:
		_page.ops().restack("feat-b")
		await _until(func() -> bool: return flows.check_form.visible and not flows.check().is_empty())
		await _dialog("restack-runs-here", flows.check_form, flows.dialog_lines())
	_git(repo, ["worktree", "add", "-q", wt_b, "feat-b"])
	session.refresh()
	_page.ops().restack("feat-b")
	await _until(func() -> bool:
		return (flows.check_form.visible and not flows.check().is_empty() and bool(flows.check()["can_apply"])
				and not bool((flows.check()["conflict"] as Dictionary).get("switches", true))))
	await _dialog("restack-conflict", flows.check_form, flows.dialog_lines())
	flows.check_form.submit()
	await _until(func() -> bool: return Paths.same(_page.active_view().session.toplevel(), wt_b))
	var view_b: WorktreeView = _page.active_view()
	await _until(func() -> bool: return view_b.banner_text().begins_with("Restacking"))
	_main.toasts().close_all()
	_lines = PackedStringArray(["banner: " + view_b.banner_text()])
	await _shot("banner")
	_page.show_worktree(repo)
	var bar: StackBar = _page.active_view().stack_bar()
	await _until(func() -> bool: return not bar.note_text().is_empty())
	await _shot("paused-note")
	_git(wt_b, ["rebase", "--abort"])


# --- The repositories ---------------------------------------------------------------

## `dir`/app with an untracked file and a remote, on ada/remember-the-last-user,
## stacked on ada/login-form-validation, stacked on ada/session-store (in
## worktree `session-store`); ada/passkey-login also on
## ada/login-form-validation; all pushed but the top and the fork; branch
## `other` from main.
func _build_stack(dir: String) -> void:
	var repo: String = dir.path_join("app")
	var remote: String = dir.path_join("origin.git")
	DirAccess.make_dir_recursive_absolute(repo)
	DirAccess.make_dir_recursive_absolute(remote)
	_git(remote, ["init", "-q", "--bare", "-b", "main"])
	_init_repo(repo)
	_commit(repo, "README.md", "# App\n", "Start the app")
	_commit(repo, "app.gd", "extends Node\n", "Add the main scene")
	_git(repo, ["remote", "add", "origin", remote])
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_git(repo, ["checkout", "-q", "-b", "ada/session-store"])
	_commit(repo, "a.txt", "a\n", "Add the session store")
	_commit(repo, "a2.txt", "a2\n", "Expire old sessions")
	_git(repo, ["push", "-q", "-u", "origin", "ada/session-store"])
	_git(repo, ["checkout", "-q", "-b", "ada/login-form-validation"])
	_commit(repo, "b1.txt", "b1\n", "Add the login form")
	_commit(repo, "b2.txt", "b2\n", "Check the password")
	_commit(repo, "b3.txt", "b3\n", "Show login errors")
	_git(repo, ["push", "-q", "-u", "origin", "ada/login-form-validation"])
	_git(repo, ["checkout", "-q", "-b", "ada/passkey-login"])
	_commit(repo, "x.txt", "x\n", "Try a passkey login")
	_git(repo, ["checkout", "-q", "ada/login-form-validation"])
	_git(repo, ["checkout", "-q", "-b", "ada/remember-the-last-user"])
	_commit(repo, "c.txt", "c\n", "Remember the last user")
	for link: Array in [["ada/login-form-validation", "ada/session-store"],
			["ada/remember-the-last-user", "ada/login-form-validation"], ["ada/passkey-login", "ada/login-form-validation"]]:
		_git(repo, ["config", "branch.%s.gitbelloParent" % link[0], link[1]])
		_git(repo, ["config", "branch.%s.gitbelloParentTip" % link[0], _out_of(repo, ["rev-parse", link[1]])])
	_git(repo, ["branch", "other", "main"])
	_git(repo, ["worktree", "add", "-q", dir.path_join("session-store"), "ada/session-store"])
	_write(repo, "notes.md", "an untracked note\n")


func _init_repo(repo: String) -> void:
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Ada Lovelace"])
	_git(repo, ["config", "user.email", "ada@example.com"])


func _commit(repo: String, file: String, text: String, message: String) -> void:
	_write(repo, file, text)
	_git(repo, ["add", file])
	_git(repo, ["commit", "-q", "-m", message])


func _write(repo: String, file: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(repo.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


static func _git(repo: String, args: PackedStringArray) -> void:
	var output: Array = []
	var code: int = OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	if code != 0:
		printerr("git %s: %s" % [" ".join(args), output])


static func _out_of(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


# --- Shots --------------------------------------------------------------------------

func _below(control: Control) -> Vector2:
	return control.get_global_rect().position + Vector2(0, control.size.y)


## Shoots `menu` with its submenu `title` open beside its row.
func _with_submenu(step: String, menu: ActionMenu, title: String) -> void:
	await _frames(2)
	var sub: ActionMenu = menu.submenu(title)
	if sub == null:
		printerr("stack_screenshots: %s: no %s submenu" % [step, title])
		await _shot(step, menu)
		menu.hide()
		return
	var row: int = 0
	for i: int in menu.item_count:
		if menu.get_item_text(i) == title:
			row = i
	var at: Vector2 = _anchor + Vector2(menu.size.x - 4, float(menu.size.y) * row / maxi(1, menu.item_count))
	sub.position = Vector2i(at)
	sub.reset_size()
	sub.popup()
	await _shot(step, menu, sub, at)
	sub.hide()
	menu.hide()


## Shoots dialog `window` drawn in at the middle of the window, printing
## `lines`, then closes it.
func _dialog(step: String, window: Window, lines: PackedStringArray) -> void:
	await _frames(12)
	_anchor = (Vector2(root.size) - Vector2(window.size)) / 2.0
	_lines = PackedStringArray(["%s [%s]" % [window.title, (window as AcceptDialog).get_ok_button().text]]) + lines
	await _shot(step, window)
	window.hide()
	await _frames(3)


## Shoots `chip`'s tooltip card drawn in below it (an off-screen window shows
## no tooltips).
func _card(chip: StackChip, step: String) -> void:
	var panel: PanelContainer = PanelContainer.new()
	panel.theme_type_variation = &"TooltipPanel"
	panel.add_child(chip.call(&"_make_custom_tooltip", chip.tooltip_text) as Control)
	_page.add_child(panel)
	panel.top_level = true
	panel.position = _below(chip) + Vector2(8, 6)
	print("  %s: %s" % [step, " | ".join(chip.tooltip_lines())])
	await _shot(step)
	panel.queue_free()


## The window, with `popup` (and `extra` at `extra_at`) drawn in at
## `_anchor` and its items printed, then a 2x crop of the stack bar.
func _shot(step: String, popup: Window = null, extra: Window = null, extra_at: Vector2 = Vector2.ZERO) -> void:
	await _frames(20)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	var drawn: Rect2i = Rect2i()
	if popup != null and popup.visible:
		drawn = _draw_in(image, popup, Vector2i(_anchor))
		_print_window(step, popup)
		if extra != null and extra.visible:
			drawn = drawn.merge(_draw_in(image, extra, Vector2i(extra_at)))
			_print_window(step + " ▸", extra)
	elif popup != null:
		printerr("stack_screenshots: %s: the window did not open" % step)
	_step += 1
	var path: String = _out.path_join("%02d-%s%s.png" % [_step, step, _suffix])
	image.save_png(path)
	var bar: StackBar = _page.active_view().stack_bar()
	var full: Rect2i = Rect2i(Vector2i.ZERO, image.get_size())
	var area: Rect2i = Rect2i(bar.get_global_rect()).intersection(full)
	area.position.y = maxi(0, area.position.y - 40)
	area.size.y += 40
	if drawn.has_area():
		area = area.merge(drawn)
	area.size.y += 110
	area = area.intersection(full)
	if area.has_area():
		var crop: Image = image.get_region(area)
		crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
		crop.save_png(_out.path_join("%02d-%s%s-2x.png" % [_step, step, _suffix]))
	print("SHOT ", path)
	for line: String in _lines:
		print("  %s" % line)
	_lines = PackedStringArray()
	var chips: PackedStringArray = PackedStringArray()
	for chip: StackChip in bar.chips():
		var texts: Dictionary = chip.texts()
		var marks: PackedStringArray = PackedStringArray()
		if int(texts["ahead"]) > 0:
			marks.append("↑%d" % int(texts["ahead"]))
		if bool(texts["merged"]):
			marks.append("merged")
		if bool(texts["out_of_date"]):
			marks.append("amber")
		chips.append(("[%s]" if bool(texts["current"]) else "%s") % (String(texts["name"])
				+ (" " + " ".join(marks) if not marks.is_empty() else "")))
	print("  bar%s: %s" % ["" if bar.bar_shown() else " (hidden)", " › ".join(chips)])
	if not bar.strip_text().is_empty():
		print("  strip: %s [%s] [×]" % [bar.strip_text(), bar.restack_button().text])
	if not bar.note_text().is_empty():
		print("  note: %s [%s]" % [bar.note_text(), bar.show_button().text])
	if not bar.undo_text().is_empty():
		print("  undo strip: %s%s [%s] [×]" % [bar.undo_text(), " [%s]" % bar.delete_button().text
				if bar.delete_button().visible else "", bar.undo_button().text])


func _draw_in(image: Image, window: Window, where: Vector2i) -> Rect2i:
	var picture: Image = window.get_texture().get_image()
	picture.convert(image.get_format())
	where.x = clampi(where.x, 0, maxi(0, image.get_width() - picture.get_width()))
	where.y = clampi(where.y, 0, maxi(0, image.get_height() - picture.get_height()))
	image.blit_rect(picture, Rect2i(Vector2i.ZERO, picture.get_size()), where)
	return Rect2i(where, picture.get_size())


func _print_window(step: String, window: Window) -> void:
	if window is PopupMenu:
		var popup: PopupMenu = window as PopupMenu
		for i: int in popup.item_count:
			if popup.is_item_separator(i):
				continue
			var line: String = popup.get_item_text(i)
			if popup.is_item_disabled(i):
				line += "  (disabled: %s)" % popup.get_item_tooltip(i)
			print("  %s: %s" % [step, line])
	elif window is BranchPopover:
		var popover: BranchPopover = window as BranchPopover
		print("  %s: %s | %s" % [step, popover.header_text(), ", ".join(popover.row_labels())])


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		printerr("stack_screenshots: timed out after shot %d" % _step)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
