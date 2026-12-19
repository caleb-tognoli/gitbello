extends Node
## History's filter in numbered shots, dark then light, each with a 2x crop
## of the search field and the top of the list: the whole history; a text
## matching a commit's body (highlighted, the details mark it); the options
## with Show on All, then Matches picked; only matches (the badge on the
## options button); a path being typed with the completion list; the path's chip
## under the field and its commits linked by dotted edges (with a 3x crop of
## the graph); two paths, a chip each; a path left out (`-path:`, its chip
## reading "not"); paths with text; Show All with paths;
## qualifiers: `au` offering the author key, the people after `author:`, the
## chips (author, since, no merges) listing their commits, the branches
## after `on:`, the + kinds menu, chips wrapping onto two lines; History of ▸ in the Changes list's menu (the file, then its
## folders); a folder's history across a merged branch, highlighted (Show
## All) then listed alone (3x graph crop); a file's history listed alone;
## History of… from the palette (the empty field's placeholder, then a
## folder typed and added); a tag's name matching (marked in its chips),
## `HEAD~2`, a branch only on another branch ("On another branch") and the
## All branches Enter shows with its commit selected, a commit on no branch;
## then the light theme (with the options on Matches, the left-out path, the people after
## `author:`, the chips, the tag's name and "On another branch"). Each shot
## prints the field's count, Show, the badge, the filters and the rows
## (match, dotted edges). Builds its
## repository in `<work>` (throwaway); it saves the Show setting, so launch
## with `GITBELLO_CONFIG` set to a scratch file.
##
##   --work=<empty dir> --out=<dir>

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 0
var _day: int = 0
## Where the next popup was opened, in window coordinates (popups of the
## off-screen window are moved on screen, so they are drawn in here).
var _anchor: Vector2 = Vector2.ZERO
## A submenu drawn beside the next shot's menu (its title), or "".
var _beside: String = ""
## The commit made and reset away (on no branch).
var _lost: String = ""


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("history_filter_screenshots: pass --work=<empty dir> --out=<dir> with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = work.path_join("filter")
	_build_repo(repo)
	Core.set_history_only_matches(false)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	Actions.run_action(&"view.theme_dark")
	if Core.history_compact():
		Actions.run_action(&"history.toggle_compact")
	if not Core.history_graph():
		Actions.run_action(&"history.toggle_graph")
	var page: RepoTab = main.open_repo(repo)
	page.show_view(WorktreeView.View.HISTORY)
	var history: HistoryView = page.history()
	var session: RepoSession = page.session
	var list: CommitList = history.commit_list()
	var field: FilterField = history.search_field()
	if not await _wait(func() -> bool: return session.is_ready() and list.row_count() == 12):
		return
	await _shot(history, "whole-history")

	# A text matching a body: highlighted among the rest.
	field.set_text("widget")
	if not await _wait(func() -> bool: return history.status_text().contains("/")):
		return
	await _shot(history, "text-matches-body")

	# The options: Show on All, then Matches picked.
	await _options_shot(history, "show-options")
	var show: SegmentedControl = history.options_popover().control("show") as SegmentedControl
	print("SHOW tooltips: ", show.choice_button("all").tooltip_text.replace("\n", " | "), " / ",
			show.choice_button("matches").tooltip_text.replace("\n", " | "))
	show.choice_button("matches").pressed.emit()
	await _popup_shot(history.options_popover(), "show-matches-picked")
	history.options_popover().hide()

	# Only the matches.
	if not await _wait(func() -> bool: return list.row_count() == 3):
		return
	await _shot(history, "only-matches")

	# A path: typed, offered, taken with Tab.
	field.set_text("")
	field.focus_text()
	field.set_text("src/a")
	if not await _wait(func() -> bool: return history.filter_completion().visible):
		return
	print("COMPLETION: ", history.filter_completion().tokens())
	await _shot(history, "path-completion")
	_key(KEY_DOWN)
	await _shot(history, "path-completion-down")
	_key(KEY_UP)
	_key(KEY_TAB)
	if not await _wait(func() -> bool: return list.row_count() == 5 and not bool(session.search_info().get("pending", true))):
		return
	await _shot(history, "path-chip-dotted-edges", true)

	# Two paths, a chip each (the second pasted as a filter).
	field.set_text("path:docs/")
	if not await _wait(func() -> bool: return history.paths().size() == 2 and list.row_count() == 7):
		return
	await _shot(history, "two-paths")
	if not await _left_out_shot(history, list, "left-out-path"):
		return

	# Paths and text.
	field.set_text("panel")
	if not await _wait(func() -> bool: return list.row_count() == 3 and history.status_text() == "3"):
		return
	await _shot(history, "paths-and-text")

	# Show All: the paths' matches highlighted in the whole graph.
	Actions.run_action(&"history.show_all")
	if not await _wait(func() -> bool: return list.row_count() == 12 and history.status_text().contains("/")):
		return
	await _shot(history, "show-all-with-paths")
	field.set_text("")
	history.set_paths(PackedStringArray())

	# Qualifiers: a key offered, then its values; chips; a kinds menu.
	Actions.run_action(&"history.show_matches")
	if not await _filter_shots(history, ""):
		return
	history.set_filters(PackedStringArray(["author:Grace Hopper", "on:v0.8.2"]))
	await get_tree().process_frame
	await get_tree().process_frame
	var add: Button = history.filter_chips().add_button()
	_anchor = add.get_global_rect().position + Vector2(0.0, add.size.y)
	add.pressed.emit()
	await _popup_shot(history.filter_menu(), "filter-kinds-menu")
	history.filter_menu().hide()
	history.set_filters(PackedStringArray(["author:Grace Hopper", "since:2026-03-05", "until:week", "merges:none",
			"on:main", "path:src/app/ui/", "path:docs/panel.md", "path:.github/"]))
	if not await _wait(func() -> bool: return history.filter_chips().flow().line_count() >= 2 \
			and not bool(session.search_info().get("pending", true))):
		return
	print("LINES %d overflows=%s" % [history.filter_chips().flow().line_count(), history.filter_chips().flow().overflows()])
	await _shot(history, "filter-chips-wrapped")
	history.set_filters(PackedStringArray())
	Actions.run_action(&"history.show_all")

	# History of ▸ in the Changes list's menu.
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	if not await _wait(func() -> bool: return session.change_count() == 1):
		return
	var rows: VirtualList = changes.list()
	rows.select_only(0)
	await get_tree().process_frame
	_anchor = rows.get_global_rect().position + Vector2(120, rows.row_height() * 0.5)
	rows.context_menu_requested.emit(0, Vector2(120, rows.row_height() * 0.5))
	_beside = "History of"
	await _menu_shot(changes.context_menu(), "folder-history-menu")
	changes.context_menu().hide()

	# A folder's history across the merged branch: highlighted while Show is
	# All (History of leaves it alone), then listed alone.
	FolderHistory.request("src/parser/")
	if not await _wait(func() -> bool: return page.view == WorktreeView.View.HISTORY \
			and history.status_text().ends_with("/2")):
		return
	await _shot(history, "folder-history-all", true)
	Actions.run_action(&"history.show_matches")
	if not await _wait(func() -> bool: return list.row_count() == 2 \
			and not bool(session.search_info().get("pending", true))):
		return
	await _shot(history, "folder-history", true)

	# A file's history (History of the file), listed alone.
	FolderHistory.request("src/app/main.gd")
	if not await _wait(func() -> bool: return list.row_count() == 3 \
			and not bool(session.search_info().get("pending", true))):
		return
	await _shot(history, "file-history-of", true)

	# History of… from the palette: the field waits for a file or folder.
	history.set_paths(PackedStringArray())
	Actions.run_action(&"history.show_matches")
	if not await _wait(func() -> bool: return list.row_count() == 12):
		return
	Actions.run_action(&"history.folder_history")
	await get_tree().process_frame
	print("PLACEHOLDER '%s'" % field.text_box().placeholder_text)
	await _shot(history, "palette-path-entry")
	field.set_text("src/")
	if not await _wait(func() -> bool: return history.filter_completion().visible):
		return
	await _shot(history, "palette-folder-entry")
	_key(KEY_TAB)
	if not await _wait(func() -> bool: return Core.history_only_matches() and list.row_count() == 8 \
			and not bool(session.search_info().get("pending", true))):
		return
	await _shot(history, "palette-folder-history")

	# Revisions and ref names: a tag's name, HEAD~2, another branch, no branch.
	history.set_paths(PackedStringArray())
	Actions.run_action(&"history.show_all")
	if not await _refs_shots(history, "", true):
		return

	# Light.
	Actions.run_action(&"view.theme_light")
	history.set_paths(PackedStringArray())
	Actions.run_action(&"history.show_all")
	field.set_text("widget")
	if not await _wait(func() -> bool: return list.row_count() == 12 and history.status_text().contains("/")):
		return
	await _shot(history, "light-text-matches-body")
	Actions.run_action(&"history.show_matches")
	if not await _wait(func() -> bool: return list.row_count() == 3):
		return
	await _options_shot(history, "light-show-matches-options")
	history.options_popover().hide()
	field.set_text("")
	history.set_paths(PackedStringArray(["src/app/"]))
	if not await _wait(func() -> bool: return list.row_count() == 5 and not bool(session.search_info().get("pending", true))):
		return
	await _shot(history, "light-path-chip-dotted-edges", true)
	history.set_paths(PackedStringArray(["src/app/", "docs/"]))
	if not await _wait(func() -> bool: return list.row_count() == 7):
		return
	await _shot(history, "light-two-paths")
	if not await _left_out_shot(history, list, "light-left-out-path"):
		return
	history.set_paths(PackedStringArray())
	if not await _filter_shots(history, "light-"):
		return
	Actions.run_action(&"history.show_all")
	if not await _refs_shots(history, "light-", false):
		return
	Actions.run_action(&"view.theme_dark")
	Core.set_history_only_matches(false)
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## `au` offering the author key, Tab, the people, the chips of an author,
## a date and No merges listing Grace's commits, `on:` offering the
## branches; shot names start with `prefix`. False when a wait timed out.
## A file left out beside the two paths (`-path:docs/panel.md`), shot as
## `file_name`; the paths alone again after. False when a wait timed out.
func _left_out_shot(history: HistoryView, list: CommitList, file_name: String) -> bool:
	var before: PackedStringArray = history.filters()
	var rows: int = list.row_count()
	history.add_filter("-path:docs/panel.md")
	var session: RepoSession = history.session
	if not await _wait(func() -> bool: return list.row_count() < rows \
			and not bool(session.search_info().get("pending", true))):
		return false
	await _shot(history, file_name)
	history.set_filters(before)
	return await _wait(func() -> bool: return list.row_count() == rows)


func _filter_shots(history: HistoryView, prefix: String) -> bool:
	var session: RepoSession = history.session
	var list: CommitList = history.commit_list()
	var field: FilterField = history.search_field()
	var completion: FilterCompletionList = history.filter_completion()
	field.set_text("")
	field.focus_text()
	field.set_text("a")
	field.set_text("au")
	field.text_box().caret_column = field.text().length()
	if not await _wait(func() -> bool: return completion.visible and completion.tokens().has("author:")):
		return false
	print("COMPLETION: ", completion.tokens())
	await _shot(history, prefix + "filter-key-completion")
	_key(KEY_TAB)
	if not await _wait(func() -> bool: return completion.tokens().has("author:Grace Hopper")):
		return false
	print("COMPLETION: ", completion.tokens())
	await _shot(history, prefix + "filter-author-values")
	_key(KEY_DOWN)
	_key(KEY_TAB)
	history.add_filter("since:2026-03-05")
	history.add_filter("merges:none")
	if not await _wait(func() -> bool: return history.filters().size() == 3 and list.row_count() == 2 \
			and not bool(session.search_info().get("pending", true))):
		return false
	await _shot(history, prefix + "filter-chips")
	field.focus_text()
	field.set_text("o")
	field.set_text("on:")
	field.text_box().caret_column = field.text().length()
	if not await _wait(func() -> bool: return completion.tokens().has("on:feature-login")):
		return false
	print("COMPLETION: ", completion.tokens())
	await _shot(history, prefix + "filter-ref-values")
	field.set_text("")
	history.set_filters(PackedStringArray())
	return true


## A tag's name, (all) `HEAD~2`, a branch on another branch and (all) Enter
## showing it, (all) a commit on no branch; shot names start with
## `prefix`. False when a wait timed out.
func _refs_shots(history: HistoryView, prefix: String, all: bool) -> bool:
	var session: RepoSession = history.session
	var list: CommitList = history.commit_list()
	var field: FilterField = history.search_field()
	field.set_text("v0.8")
	if not await _wait(func() -> bool: return list.row_count() == 12 and history.status_text() == "1/1" \
			and history.details().summary_text() == "Polish the app"):
		return false
	await _shot(history, prefix + "tag-name-match")
	if all:
		field.set_text("HEAD~2")
		if not await _wait(func() -> bool: return history.status_text() == "1/1" \
				and history.details().summary_text() == "Tweak the panel colours"):
			return false
		await _shot(history, prefix + "revision-match")
	field.set_text("feature-log")
	if not await _wait(func() -> bool: return history.status_text() == tr("On another branch")):
		return false
	print("TOOLTIP '%s'" % history.search_field().count_label().tooltip_text.replace("\n", " | "))
	await _shot(history, prefix + "on-another-branch")
	if not all:
		field.set_text("")
		return true
	field.focus_text()
	_key(KEY_ENTER)
	if not await _wait(func() -> bool: return bool(session.history_info().get("all_branches", false)) \
			and history.details().summary_text() == "Login form" and history.status_text() == "1/1"):
		return false
	await _shot(history, prefix + "another-branch-shown", true)
	history.set_all_branches(false)
	if not await _wait(func() -> bool: return list.row_count() == 12):
		return false
	field.set_text(_lost)
	if not await _wait(func() -> bool: return history.status_text() == tr("Not on any branch")):
		return false
	await _shot(history, prefix + "not-on-any-branch")
	field.set_text("")
	return true


## Presses `keycode` in the focused control.
func _key(keycode: Key) -> void:
	var event: InputEventKey = InputEventKey.new()
	event.keycode = keycode
	event.physical_keycode = keycode
	event.pressed = true
	get_viewport().push_input(event)
	var release: InputEventKey = event.duplicate() as InputEventKey
	release.pressed = false
	get_viewport().push_input(release)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("history_filter_screenshots: timed out after shot %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _settle() -> void:
	for frame: int in 30:
		await get_tree().process_frame


## The window, a 2x crop of the search field and the top of the list and,
## with `graph`, a 3x crop of the graph's column.
func _shot(history: HistoryView, shot_name: String, graph: bool = false) -> void:
	await _settle()
	var image: Image = get_viewport().get_texture().get_image()
	_save(image, history, shot_name, graph)


func _save(image: Image, history: HistoryView, shot_name: String, graph: bool) -> void:
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, shot_name])
	image.save_png(path)
	var left: Control = history.left_pane()
	var bar: Rect2 = history.search_field().get_global_rect()
	_crop(image, Rect2(left.global_position.x, bar.position.y - 6.0, left.size.x, bar.size.y + 140.0), 2,
			"%02d-%s-crop.png" % [_step, shot_name])
	if graph:
		var list: Rect2 = history.commit_list().get_global_rect()
		_crop(image, Rect2(list.position.x, list.position.y, 110.0, history.commit_list().row_height() * 9.0), 3,
				"%02d-%s-graph.png" % [_step, shot_name])
	_print_state(history, path)


func _crop(image: Image, area: Rect2, scale: int, file_name: String) -> void:
	var rect: Rect2i = Rect2i(area).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if rect.size.x <= 0 or rect.size.y <= 0:
		return
	var crop: Image = image.get_region(rect)
	crop.resize(rect.size.x * scale, rect.size.y * scale, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(file_name))


func _print_state(history: HistoryView, path: String) -> void:
	var session: RepoSession = history.session
	print("SHOT %s count='%s' filters=%s show=%s badge=%d details='%s' marks=%s" % [path, history.status_text(),
			history.filters(), history.options_popover().value("show"), history.search_field().options_badge().count,
			history.details().summary_text(), history.details().header().body_marks()])
	for row: Dictionary in session.graph_rows(0, mini(history.commit_list().row_count(), 12)):
		var dotted: int = 0
		var segments: PackedInt32Array = row["segments"]
		for i: int in range(0, segments.size(), 4):
			if segments[i] & 4:
				dotted += 1
		print("  %s %s%s" % ["*" if bool(row["match"]) else " ", String(row["subject"]),
				"  (dotted %d)" % dotted if dotted > 0 else ""])


## The window with `popup` (a separate window) drawn in at `_anchor`.
func _popup_shot(popup: Window, shot_name: String) -> void:
	await _settle()
	var image: Image = get_viewport().get_texture().get_image()
	if popup.visible:
		var where: Vector2i = _blit(image, popup.get_texture().get_image(), Vector2i(_anchor))
		if popup is ActionMenu and not _beside.is_empty():
			var child: ActionMenu = (popup as ActionMenu).submenu(_beside)
			if child != null:
				child.popup(Rect2i(Vector2i(-10000, -10000), Vector2i.ZERO))
				for frame: int in 5:
					await get_tree().process_frame
				var sub_image: Image = child.get_texture().get_image()
				child.hide()
				_blit(image, sub_image, where + Vector2i(popup.size.x - 4, 0))
				for i: int in child.item_count:
					print("  %s ▸ %s" % [_beside, child.get_item_text(i)])
		_beside = ""
	else:
		printerr("history_filter_screenshots: %s: the popup did not open" % shot_name)
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, shot_name])
	image.save_png(path)
	print("SHOT ", path)


## Opens the search field's options and shoots them drawn in under the
## options button, right edges aligned.
func _options_shot(history: HistoryView, shot_name: String) -> void:
	var field: FilterField = history.search_field()
	field.open_options()
	await get_tree().process_frame
	var button: Rect2 = field.options_button().get_global_rect()
	_anchor = Vector2(button.end.x - float(history.options_popover().size.x), button.end.y)
	await _popup_shot(history.options_popover(), shot_name)


func _menu_shot(menu: ActionMenu, shot_name: String) -> void:
	await _popup_shot(menu, shot_name)


## Draws `top` onto `image` at `where`, kept inside; returns where it went.
func _blit(image: Image, top: Image, where: Vector2i) -> Vector2i:
	top.convert(image.get_format())
	var at: Vector2i = Vector2i(clampi(where.x, 0, maxi(0, image.get_width() - top.get_width())),
			clampi(where.y, 0, maxi(0, image.get_height() - top.get_height())))
	image.blit_rect(top, Rect2i(Vector2i.ZERO, top.get_size()), at)
	return at


## Rows newest first: Fix startup crash, CI config, Tweak the panel colours,
## Docs for the panel (body: widget), Add the panel, Merge branch 'parser',
## Polish the app (tag v0.8.2), Readme, Parse nested widgets, Add the
## parser (body: widget), Write the guide, Start the app, a day apart from
## 2026-03-01; Write the guide, Docs for the panel and CI config by Grace
## Hopper, the rest by Ada Lovelace; branch
## feature-login (Login form, on Readme) is not merged; "Lost work" was reset
## away; and an uncommitted change in src/app/ui/panel.gd.
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_commit(repo, "src/app/main.gd", "start\n", "Start the app")
	_commit(repo, "docs/guide.md", "# Guide\n", "Write the guide", "Grace Hopper")
	_git(repo, ["checkout", "-q", "-b", "parser"])
	_commit(repo, "src/parser/read.rs", "fn read() {}\n", "Add the parser\n\nReads the widget format.")
	_commit(repo, "src/parser/read.rs", "fn read() { nested() }\n", "Parse nested widgets")
	_git(repo, ["checkout", "-q", "main"])
	_commit(repo, "README.md", "# Filter\n", "Readme")
	_commit(repo, "src/app/main.gd", "start\npolish\n", "Polish the app")
	_git(repo, ["-c", "user.name=Ada Lovelace", "-c", "user.email=ada@example.com", "tag", "-a", "v0.8.2", "-m",
			"Release 0.8.2"])
	_git(repo, ["checkout", "-q", "-b", "feature-login", "HEAD~1"])
	_commit(repo, "src/app/login.gd", "login\n", "Login form")
	_git(repo, ["checkout", "-q", "main"])
	_day += 1
	_dated()
	_git(repo, ["-c", "user.name=Ada Lovelace", "-c", "user.email=ada@example.com", "merge", "-q", "--no-ff",
			"-m", "Merge branch 'parser'", "parser"])
	_commit(repo, "src/app/ui/panel.gd", "panel\n", "Add the panel")
	_commit(repo, "docs/panel.md", "# Panel\n", "Docs for the panel\n\nExplains the widget list.", "Grace Hopper")
	_commit(repo, "src/app/ui/panel.gd", "panel\ncolours\n", "Tweak the panel colours")
	_commit(repo, ".github/ci.yml", "on: push\n", "CI config", "Grace Hopper")
	_commit(repo, "src/app/main.gd", "start\npolish\nfix\n", "Fix startup crash")
	_commit(repo, "lost.txt", "lost\n", "Lost work")
	_lost = _git(repo, ["rev-parse", "HEAD"])
	_git(repo, ["reset", "-q", "--hard", "HEAD~1"])
	_write(repo.path_join("src/app/ui/panel.gd"), "panel\ncolours\nwip\n")


func _commit(repo: String, file: String, text: String, message: String, author: String = "Ada Lovelace") -> void:
	_write(repo.path_join(file), text)
	_git(repo, ["add", "."])
	_day += 1
	_dated()
	var email: String = author.split(" ")[0].to_lower() + "@example.com"
	_git(repo, ["-c", "user.name=" + author, "-c", "user.email=" + email, "commit", "-q", "-m", message])


## Dates the next commit `_day` days after a fixed start.
func _dated() -> void:
	var date: String = "2026-03-%02dT10:00:00+00:00" % _day
	OS.set_environment("GIT_AUTHOR_DATE", date)
	OS.set_environment("GIT_COMMITTER_DATE", date)


func _write(path: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
