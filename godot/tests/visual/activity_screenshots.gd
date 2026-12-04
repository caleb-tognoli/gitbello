extends Node
## The Activity tab (docs/ACTIVITY.md) in numbered shots, dark then light:
## the week's summary (2x crop of the grid), a cell picked (2x crop), a
## repository's week, a day, a Left cell, a filter, no match, last week, a
## week with only loose ends, a narrow window (the panel under the grid), a
## panel row opened on History and Home's Views (2x crop); then reads in
## progress (placeholder rows, loose ends still read, the last week kept
## faded while another is read: the page's read hooks stand in for the
## core), and long names (a long repository, a 60-character branch, long
## subjects and shelf, two repositories named alike): a cell, the week, the
## summary, a narrow window and Italian (2x crops of the panel). Each shot
## prints the grid's rows (with each cell's hover card) and the panel's rows
## with their cards.
## Builds five repositories (one idle) with remotes in `<work>` with commits
## dated through this week: pass --work=<empty dir> --out=<dir> and launch
## windowed with `GITBELLO_CONFIG` and `GIT_CONFIG_GLOBAL` set to scratch
## files (it quits without them; the script writes an identity into the
## latter).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const DAY: int = 86400
const LONG_REPO: String = "gitbello-enterprise-integrations"
const LONG_BRANCH: String = "feature/activity-detail-readable-with-very-long-branch-names"

var _out: String = ""
var _step: int = 1
var _week: int = 0
var _offset: int = 0
var _now: int = 0
var _work: String = ""


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	var global: String = OS.get_environment("GIT_CONFIG_GLOBAL")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty() or global.is_empty():
		printerr("activity_screenshots: pass --work=<empty dir> --out=<dir> with GITBELLO_CONFIG and GIT_CONFIG_GLOBAL set")
		get_tree().quit(2)
		return
	var identity: FileAccess = FileAccess.open(global, FileAccess.WRITE)
	identity.store_string("[user]\n\tname = Sam Rivera\n\temail = sam@example.com\n[init]\n\tdefaultBranch = main\n")
	identity.close()
	DirAccess.make_dir_recursive_absolute(_out)
	_now = int(Time.get_unix_time_from_system())
	_offset = RelativeDate.local_offset()
	_week = Core.activity_week_start(_now, _offset)
	_work = work
	var orbit: String = work.path_join("orbit")
	var atlas: String = work.path_join("atlas")
	_build_orbit(work, orbit)
	_build_atlas(work, atlas)
	# notes: idle, everything pushed long ago.
	var notes: String = work.path_join("notes")
	_git(work, ["init", "-q", "--bare", "notes.git"])
	_git(work, ["init", "-q", "-b", "main", "notes"])
	_git(notes, ["remote", "add", "origin", work.path_join("notes.git")])
	_commit(notes, -60, 10, 0, "notes.txt", "Start the notes")
	_git(notes, ["push", "-q", "-u", "origin", "main"])
	OS.unset_environment("GIT_AUTHOR_DATE")
	OS.unset_environment("GIT_COMMITTER_DATE")
	Core.library_add(orbit)
	Core.library_add(atlas)
	Core.library_add(notes)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	while main.tab_bar().tab_count > 0:
		main.close_tab(0)
	var activity: ActivityPage = main.activity()
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		Actions.run_action(&"view.activity")
		activity.show_week(_week)
		if not await _read(activity):
			return
		var grid: ActivityGrid = activity.grid()
		await _shot("summary-" + theme, activity, _grid_area(activity))
		var orbit_path: String = String(grid.rows()[0]["repo"])
		var thursday: int = 3
		grid.set_pick(ActivityGrid.Pick.CELL, orbit_path, thursday)
		await _shot("cell-orbit-thursday-" + theme, activity, _grid_area(activity))
		grid.set_pick(ActivityGrid.Pick.REPO, orbit_path)
		await _shot("repository-week-" + theme, activity)
		grid.set_pick(ActivityGrid.Pick.DAY, "", 1)
		await _shot("day-tuesday-" + theme, activity)
		grid.set_pick(ActivityGrid.Pick.LEFT, orbit_path)
		await _shot("left-behind-orbit-" + theme, activity)
		grid.set_pick(ActivityGrid.Pick.NONE)
		activity.filter_field().set_text("telemetry")
		await _shot("filter-telemetry-" + theme, activity)
		activity.filter_field().set_text("nothing matches this")
		await _shot("no-match-" + theme, activity)
		activity.filter_field().clear_filters()
		activity.previous_week()
		if not await _read(activity):
			return
		await _shot("last-week-" + theme, activity)
		activity.show_week(_week - 6 * 7 * DAY)
		if not await _read(activity):
			return
		await _shot("only-left-behind-" + theme, activity)
		activity.show_week(_week)
		if not await _read(activity):
			return
		# Narrow: the panel goes under the grid.
		var full: Vector2i = DisplayServer.window_get_size()
		DisplayServer.window_set_size(Vector2i(900, full.y))
		grid.set_pick(ActivityGrid.Pick.CELL, orbit_path, thursday)
		await _shot("narrow-window-" + theme, activity)
		DisplayServer.window_set_size(full)
		var row: Dictionary = _row(activity, "Retry dropped telemetry frames")
		if row.is_empty():
			printerr("activity_screenshots: the telemetry row is missing")
			get_tree().quit(1)
			return
		(row["button"] as Button).pressed.emit()
		if not await _wait(func() -> bool:
			var page: RepoTab = main.current_page()
			return page != null and page.view == WorktreeView.View.HISTORY \
					and not page.history().selected_commit().is_empty()):
			return
		await _shot("row-opened-on-history-" + theme, activity)
		main.close_tab(main.tab_bar().current_tab)
		main.open_home()
		var home: Home = main.home()
		# The Views section and the filter under it.
		if not await _wait(func() -> bool: return home.view_tile(&"activity") != null):
			return
		for frame: int in 10:
			await get_tree().process_frame
		var tile_rect: Rect2 = home.view_tile(&"activity").get_global_rect()
		var filter_rect: Rect2 = home.filter_field().get_global_rect()
		var crop: Rect2 = Rect2(Vector2(home.get_global_rect().position.x, tile_rect.position.y - 40.0),
				Vector2(home.size.x, filter_rect.end.y - tile_rect.position.y + 52.0))
		await _shot("home-views-" + theme, activity, crop)
		while main.tab_bar().tab_count > 0:
			main.close_tab(0)
		Actions.run_action(&"view.activity")
		if not await _reads_in_progress(activity, theme):
			return
		if not await _long_names(activity, theme):
			return
		while main.tab_bar().tab_count > 0:
			main.close_tab(0)
	get_tree().quit(0)


## Reads in progress, through the page's read hooks: nothing read yet
## (placeholder rows), every week's events but no loose ends, then another
## week asked for (the last one kept, faded).
func _reads_in_progress(activity: ActivityPage, theme: String) -> bool:
	activity.show_week(_week)
	if not await _read(activity):
		return false
	activity.grid().set_pick(ActivityGrid.Pick.NONE)
	# The page's own hooks go back at the end: lambdas of this script would
	# outlive it and crash the quit.
	var saved_read_of: Callable = ActivityPage.read_of
	var saved_reading: Callable = ActivityPage.reading
	ActivityPage.reading = func() -> bool: return true
	ActivityPage.read_of = func(_path: String) -> Dictionary: return {}
	activity.rebuild()
	await _shot("loading-nothing-read-" + theme, activity, _grid_area(activity))
	ActivityPage.read_of = func(path: String) -> Dictionary:
		var read: Dictionary = Core.activity(path).duplicate()
		read["left_read"] = false
		read["left"] = []
		return read
	activity.rebuild()
	await _shot("loading-left-behind-" + theme, activity)
	ActivityPage.read_of = saved_read_of
	activity.rebuild()
	ActivityPage.read_of = func(path: String) -> Dictionary:
		var read: Dictionary = Core.activity(path).duplicate()
		read["events_read"] = false
		read["events"] = []
		return read
	activity.previous_week()
	await _shot("loading-previous-week-" + theme, activity)
	ActivityPage.read_of = saved_read_of
	ActivityPage.reading = saved_reading
	activity.show_week(_week)
	return await _read(activity)


## Long names: a repository with a long name, a 60-character branch, long
## subjects and a long shelf name, and a second "atlas" told apart by its
## folder; a cell, the repository's week, the summary, a narrow window and
## Italian.
func _long_names(activity: ActivityPage, theme: String) -> bool:
	var long_repo: String = _work.path_join(LONG_REPO)
	if not DirAccess.dir_exists_absolute(long_repo):
		_build_long(long_repo)
		var mirror: String = _work.path_join("mirror").path_join("atlas")
		DirAccess.make_dir_recursive_absolute(mirror)
		_git(mirror, ["init", "-q", "-b", "main"])
		_commit(mirror, 2, 9, 0, "tiles.txt", "Mirror the atlas tiles")
		OS.unset_environment("GIT_AUTHOR_DATE")
		OS.unset_environment("GIT_COMMITTER_DATE")
	var mirror_repo: String = _work.path_join("mirror").path_join("atlas")
	Core.library_add(long_repo)
	Core.library_add(mirror_repo)
	activity.refresh()
	if not await _read(activity):
		return false
	var grid: ActivityGrid = activity.grid()
	var path: String = ""
	for row: Dictionary in grid.rows():
		if String(row["repo"]).replace("\\", "/").ends_with(LONG_REPO):
			path = String(row["repo"])
	grid.set_pick(ActivityGrid.Pick.CELL, path, 3)
	await _shot("long-names-cell-" + theme, activity, _panel_area(activity))
	grid.set_pick(ActivityGrid.Pick.REPO, path)
	await _shot("long-names-week-" + theme, activity, _panel_area(activity))
	grid.set_pick(ActivityGrid.Pick.NONE)
	await _shot("long-names-summary-" + theme, activity)
	var full: Vector2i = DisplayServer.window_get_size()
	DisplayServer.window_set_size(Vector2i(900, full.y))
	grid.set_pick(ActivityGrid.Pick.CELL, path, 3)
	await _shot("long-names-narrow-" + theme, activity)
	DisplayServer.window_set_size(full)
	TranslationServer.set_locale("it")
	await _shot("long-names-italian-" + theme, activity, _panel_area(activity))
	TranslationServer.set_locale("en")
	# The next theme's shots start from the two repositories again.
	Core.library_remove(long_repo)
	Core.library_remove(mirror_repo)
	activity.refresh()
	return await _read(activity)


## The panel, for a 2x crop.
func _panel_area(activity: ActivityPage) -> Rect2:
	for node: Node in activity.find_children("*", "PanelContainer", true, false):
		if (node as PanelContainer).theme_type_variation == &"ActivityPanel":
			return (node as Control).get_global_rect().grow(4.0)
	return Rect2()


## The grid with its column headers, for a 2x crop.
func _grid_area(activity: ActivityPage) -> Rect2:
	return activity.grid().get_global_rect().grow(8.0)


# --- Repositories -------------------------------------------------------------

## orbit: last week's start, then this week a pushed commit on main, a
## feature branch rebased onto main and fast-forwarded into it, a spike
## never pushed with a shelf, and uncommitted edits on main.
func _build_orbit(work: String, repo: String) -> void:
	_git(work, ["init", "-q", "--bare", "orbit.git"])
	_git(work, ["init", "-q", "-b", "main", "orbit"])
	_git(repo, ["remote", "add", "origin", work.path_join("orbit.git")])
	_commit(repo, -4, 10, 5, "planner.txt", "Sketch the orbit planner")
	_commit(repo, -3, 16, 20, "fixtures.txt", "Add trajectory fixtures")
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_commit(repo, 0, 9, 12, "checklist.txt", "Add the launch checklist")
	_git(repo, ["push", "-q"])
	_git_at(repo, ["switch", "-q", "-c", "feature/telemetry"], 0, 14, 30)
	_commit(repo, 1, 10, 41, "telemetry.txt", "Stream telemetry over websockets")
	_commit(repo, 1, 15, 2, "buffer.txt", "Buffer samples while offline")
	_git_at(repo, ["switch", "-q", "main"], 2, 11, 18)
	_commit(repo, 2, 11, 20, "planner.txt", "Bump the planner to 2.3")
	_git(repo, ["push", "-q"])
	_git_at(repo, ["switch", "-q", "feature/telemetry"], 2, 16, 44)
	_git_at(repo, ["rebase", "-q", "main"], 2, 16, 45)
	_commit(repo, 3, 9, 30, "retry.txt", "Retry dropped telemetry frames")
	_git_at(repo, ["switch", "-q", "main"], 3, 17, 9)
	_git_at(repo, ["merge", "-q", "--ff-only", "feature/telemetry"], 3, 17, 10)
	_git(repo, ["push", "-q"])
	_git_at(repo, ["switch", "-q", "-c", "spike/cache"], 4, 10, 0)
	_commit(repo, 4, 10, 25, "cache.txt", "Try an LRU for tile lookups")
	_commit(repo, 4, 13, 40, "cache.txt", "Measure cache hit rates")
	_write(repo.path_join("retry.txt"), "backoff: exponential\n")
	_git_at(repo, ["stash", "push", "-q", "-m", "half-done retry backoff"], 4, 18, 5)
	_git(repo, ["switch", "-q", "main"])
	_write(repo.path_join("checklist.txt"), "fuel\nweather\ncomms\n")
	_write(repo.path_join("planner.txt"), "planner 2.3\nwindows: 3\n")


## gitbello-enterprise-integrations: this week a long branch with long
## subjects, created from main, never pushed; a shelf with a long name and an
## uncommitted edit.
func _build_long(repo: String) -> void:
	_git(_work, ["init", "-q", "--bare", LONG_REPO + ".git"])
	_git(_work, ["init", "-q", "-b", "main", LONG_REPO])
	_git(repo, ["remote", "add", "origin", _work.path_join(LONG_REPO + ".git")])
	_commit(repo, -2, 10, 0, "panel.txt", "Start the integrations panel")
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_git_at(repo, ["switch", "-q", "-c", LONG_BRANCH], 3, 9, 10)
	_commit(repo, 3, 9, 40, "rows.txt",
			"Group the panel's rows under their branch and drop the repeated branch chip from every row")
	_commit(repo, 3, 11, 5, "time.txt", "Keep the time visible when the subject has to be trimmed to fit")
	_write(repo.path_join("rows.txt"), "skeleton\n")
	_git_at(repo, ["stash", "push", "-q", "-m",
			"WIP: placeholder rows for repositories still being read, before the core split"], 3, 12, 30)
	_commit(repo, 3, 14, 22, "names.txt", "Tell two repositories named alike apart by their parent folders")
	_write(repo.path_join("panel.txt"), "Start the integrations panel\nwider\n")


## atlas: a branch merged with a merge commit, then two commits on main not
## pushed yet.
func _build_atlas(work: String, repo: String) -> void:
	_git(work, ["init", "-q", "--bare", "atlas.git"])
	_git(work, ["init", "-q", "-b", "main", "atlas"])
	_git(repo, ["remote", "add", "origin", work.path_join("atlas.git")])
	_commit(repo, -5, 14, 0, "tiles.txt", "Initial atlas tiles")
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_git_at(repo, ["switch", "-q", "-c", "fix/legend-typo"], 1, 13, 15)
	_commit(repo, 1, 13, 22, "legend.txt", "Fix the legend's typo")
	_git_at(repo, ["switch", "-q", "main"], 1, 13, 39)
	_git_at(repo, ["merge", "-q", "--no-ff", "-m", "Merge branch 'fix/legend-typo'", "fix/legend-typo"], 1, 13, 40)
	_git(repo, ["push", "-q"])
	_commit(repo, 3, 11, 5, "coast.txt", "Render coastlines at low zoom")
	_commit(repo, 5, -1, 0, "glyphs.txt", "Cache the glyph atlas")


## Writes `file` (a line per commit) and commits it at `day`/`hour`:`minute`
## of the week (an hour below 0: that many hours before now).
func _commit(repo: String, day: int, hour: int, minute: int, file: String, subject: String) -> void:
	var path: String = repo.path_join(file)
	var text: String = FileAccess.get_file_as_string(path) if FileAccess.file_exists(path) else ""
	_write(path, text + subject + "\n")
	_git_at(repo, ["add", file], day, hour, minute)
	_git_at(repo, ["commit", "-q", "-m", subject], day, hour, minute)


func _git_at(repo: String, args: Array[String], day: int, hour: int, minute: int) -> void:
	var time: int = _week + day * DAY + hour * 3600 + minute * 60
	if hour < 0:
		time = _now + hour * 3600
	time = mini(time, _now - 60)
	var minutes: int = floori(absi(_offset) / 60.0)
	var zone: String = "%s%02d%02d" % ["+" if _offset >= 0 else "-", floori(minutes / 60.0), minutes % 60]
	OS.set_environment("GIT_AUTHOR_DATE", "@%d %s" % [time, zone])
	OS.set_environment("GIT_COMMITTER_DATE", "@%d %s" % [time, zone])
	_git(repo, args)


func _git(dir: String, args: Array[String]) -> void:
	var output: Array = []
	var code: int = OS.execute("git", PackedStringArray(["-C", dir]) + PackedStringArray(args), output, true)
	if code != 0:
		printerr("activity_screenshots: git %s failed: %s" % [" ".join(args), output])


func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


# --- Shots ---------------------------------------------------------------------

func _read(activity: ActivityPage) -> bool:
	# A refresh shows the loose ends it has while it reads them again: wait
	# for that read too, so no shot catches the loading line.
	if not await _wait(func() -> bool:
			return activity.read_count() == Core.library_rows().size() and not Core.activity_busy()):
		return false
	activity.rebuild()
	return true


func _row(activity: ActivityPage, text: String) -> Dictionary:
	for row: Dictionary in activity.shown_rows():
		if String(row["text"]) == text:
			return row
	return {}


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("activity_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window, then a 2x crop of `area` when it is given; prints the rows.
func _shot(file_name: String, activity: ActivityPage, area: Rect2 = Rect2()) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = "%02d-%s" % [_step, file_name]
	_step += 1
	image.save_png(_out.path_join(stem + ".png"))
	if area.has_area():
		var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
		var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale))
		rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
		var crop: Image = image.get_region(rect)
		crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
		crop.save_png(_out.path_join(stem + "-crop.png"))
	print("SHOT ", _out.path_join(stem + ".png"), " | ", activity.title_text(), " | ", activity.status_text(),
			" | pick ", activity.grid().pick(), " | held ", activity.held(), " | loading ", activity.loading().is_loading())
	for grid_row: Dictionary in activity.grid().rows():
		print("  grid %s %s total %d left %d%s%s" % [grid_row["name"], grid_row["days"], grid_row["total"], grid_row["left"],
				" (days being read)" if bool(grid_row.get("pending", false)) else "",
				" (left being read)" if bool(grid_row.get("left_pending", false)) else ""])
		var tips: Array = grid_row["tooltips"]
		for day: int in tips.size():
			if not String(tips[day]).is_empty():
				print("    day %d: %s" % [day, String(tips[day]).replace("\n", " / ")])
	print("  panel: %s · %s" % [activity.panel_title(), activity.panel_summary()])
	for row: Dictionary in activity.shown_rows():
		print("  [%s] %s · %s · %s | card: %s" % [row["section"], String(row["repo"]).get_file(), row["branch"], row["text"],
				(row["button"] as Button).tooltip_text.replace("\n", " / ")])
