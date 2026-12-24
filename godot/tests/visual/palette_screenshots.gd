extends Node
## Walks the command palette in numbered shots, dark then light, each with a
## 2x crop of the palette: a search listing files with the commands (a
## changed file's status icon, folders as details), an unchanged and a changed
## file's pick (Files), a deleted one's (Changes), the empty palette with the
## recent picks above their line and a search where a recent pick ranks
## first, a search nothing matches (its Search files row alone), and
## "shelve" listing Shelve… first, then "discard" in Italian. Each shot
## prints the rows. Pass --repo=<repo built by
## tests/visual/palette_prep.sh <new dir>> --out=<directory> and set
## GITBELLO_CONFIG to a scratch file (it saves recent picks and the
## language) before
## launching windowed; read-only on the repository.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 1
var _palette: CommandPalette = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty():
		printerr("palette_screenshots: pass --repo=<repo> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	get_window().size = Vector2i(1280, 800)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.change_count() > 0):
		return
	var view: WorktreeView = page.active_view()
	_palette = main.palette()

	Actions.run_action(&"view.theme_dark")
	# A search: files among the commands, once the tracked list lands.
	_palette.open()
	_palette.set_query("main")
	if not await _wait(func() -> bool: return "main.rs" in _palette.visible_labels()):
		return
	await _shot("search-files-dark")
	_palette.set_query("quaternion")
	await _shot("search-row-dark")
	# A file opens in Files.
	_palette.set_query("guide")
	await _shot("unchanged-file-dark")
	_palette.run_selected()
	if not await _wait(func() -> bool: return view.view == WorktreeView.View.FILES):
		return
	await _shot("unchanged-in-files-dark")
	# A changed file too.
	_palette.open()
	_palette.set_query("main.gd")
	_palette.run_selected()
	if not await _wait(func() -> bool: return view.files_view().current_path() == "src/app/main.gd"):
		return
	await _shot("changed-in-files-dark")
	# A deleted one opens Changes with its row selected.
	_palette.open()
	_palette.set_query("setup.md")
	_palette.run_selected()
	if not await _wait(func() -> bool: return view.view == WorktreeView.View.CHANGES):
		return
	await _shot("deleted-in-changes-dark")
	# An action, so the recent picks mix kinds.
	_palette.open()
	_palette.set_query("view: history")
	_palette.run_selected()
	if not await _wait(func() -> bool: return view.view == WorktreeView.View.HISTORY):
		return
	# No search text: the recent picks above their line.
	_palette.open()
	await _shot("recent-dark")
	# Searching: the recent View: History above History's own commands.
	_palette.set_query("history")
	await _shot("recent-ranks-dark")
	await _ranking("dark")

	Actions.run_action(&"view.theme_light")
	_palette.open()
	_palette.set_query("main")
	await _shot("search-files-light")
	_palette.set_query("quaternion")
	await _shot("search-row-light")
	_palette.set_query("")
	await _shot("recent-light")
	_palette.set_query("history")
	await _shot("recent-ranks-light")
	await _ranking("light")
	Actions.run_action(&"view.theme_dark")
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## Commands ranked on their own labels, and by their English ones in Italian.
func _ranking(theme_name: String) -> void:
	_palette.set_query("shelve")
	await _shot("label-first-" + theme_name)
	_palette.close()
	L10n.set_choice("it")
	_palette.open()
	_palette.set_query("discard")
	await _shot("english-in-italian-" + theme_name)
	_palette.close()
	L10n.set_choice("en")


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("palette_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _shot(file_name: String) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var stem: String = "%02d-%s" % [_step, file_name]
	_step += 1
	image.save_png(_out.path_join(stem + ".png"))
	if _palette.visible:
		var area: Rect2 = _palette.get_global_rect().grow(8.0)
		_save_crop(image, area, scale, 2, stem + "-palette.png")
	print("SHOT %s" % _out.path_join(stem + ".png"))
	if _palette.visible:
		var labels: PackedStringArray = _palette.visible_labels()
		var details: PackedStringArray = _palette.visible_details()
		print("  query \"%s\" · %d recent" % [_palette.search_text(), _palette.recent_rows()])
		for i: int in mini(labels.size(), 12):
			print("  %s%s | %s" % ["* " if i < _palette.recent_rows() else "  ", labels[i], details[i]])


func _save_crop(image: Image, area: Rect2, scale: Vector2, zoom: int, file_name: String) -> void:
	var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale))
	rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if rect.size.x <= 0 or rect.size.y <= 0:
		return
	var part: Image = image.get_region(rect)
	part.resize(part.get_width() * zoom, part.get_height() * zoom, Image.INTERPOLATE_NEAREST)
	part.save_png(_out.path_join(file_name))
