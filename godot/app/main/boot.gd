class_name Boot
extends PanelContainer
## The scene a launch starts on (docs/STARTUP.md). It draws the shell at once
## (the menu titles in their title row and the saved tabs in their places,
## the loading line below) in the saved theme, while `main.tscn` (most of the app's scripts)
## loads on a thread, then hands the window to `Main`. Uses only scripts that
## load on their own in a few milliseconds (`cargo xtask bench-startup
## --chains`): nothing here may name `Main`, `AppMenuBar` or a view.

const MAIN_SCENE: String = "res://app/main/main.tscn"
## `Main.MIN_WINDOW_SIZE` (startup_smoke checks they match).
const MIN_WINDOW_SIZE: Vector2i = Vector2i(960, 600)
## `AppMenuBar.MENUS`' titles, in order (startup_smoke checks).
const MENU_TITLES: Array[String] = ["File", "Edit", "View", "Repository", "Worktree", "Branch", "Commit",
		"Help"]
## The app's own pages a saved tab can name: kind -> [title, icon] (`Main`'s
## `TabPage`s; startup_smoke checks).
const PAGES: Dictionary[String, Array] = {"home": ["Home", &"Home"], "activity": ["Activity", &"Clock"]}

## Handed to `Main` (each taken once): the window memory that restored the
## window, whether the theme is built, when the loading line started and the
## frame the tabs' spinners reached.
static var _window_memory: WindowMemory = null
static var _themed: bool = false
static var _line_started: int = -1
static var _spin_frame: int = 0

var _menu_bar: MenuBar = MenuBar.new()
var _tabs: RepoTabBar = RepoTabBar.new()
var _line: LoadingIndicator = LoadingIndicator.new()
## Turns the saved tabs' spinners.
var _spinner: Timer = Timer.new()
var _requested: bool = false
## The window was closed while main.tscn loads: quit once it is loaded
## (quitting during the threaded load crashes).
var _quit_when_loaded: bool = false


func _init() -> void:
	StartupTrace.mark("boot")


func _ready() -> void:
	var window: Window = get_window()
	get_tree().auto_accept_quit = false
	if Core.is_shut_out():
		OS.alert(tr("gitbello is already running but doesn't answer. Close it and try again."), "gitbello")
		get_tree().quit()
		return
	window.min_size = MIN_WINDOW_SIZE
	# The frame hooked before the saved place, which `WindowMemory`
	# corrects for the title bar no longer shown (`TitleRow`).
	TitleRow.owns_window = true
	TitleRow.apply_border(window)
	_window_memory = WindowMemory.new()
	_window_memory.restore(window)
	StartupTrace.hide_window(window)
	window.content_scale_factor = ThemeManager.ui_scale(window)
	ThemeManager.min_window = MIN_WINDOW_SIZE
	ThemeManager.fit_min_size(window)
	ThemeManager.apply(self)
	_themed = true
	_build()
	_line_started = Time.get_ticks_msec()
	_line.show_loading(false, "", _line_started)
	_spinner.wait_time = AppTheme.SPINNER_SECONDS
	_spinner.timeout.connect(_spin)
	add_child(_spinner)
	_spinner.start()
	StartupTrace.mark_drawn("shell_frame")
	_requested = ResourceLoader.load_threaded_request(MAIN_SCENE, "", true) == OK
	if not _requested:
		push_error("Cannot load %s" % MAIN_SCENE)


func _process(_delta: float) -> void:
	if not _requested:
		return
	var status: ResourceLoader.ThreadLoadStatus = ResourceLoader.load_threaded_get_status(MAIN_SCENE)
	if status == ResourceLoader.THREAD_LOAD_IN_PROGRESS:
		return
	_requested = false
	var scene: PackedScene = ResourceLoader.load_threaded_get(MAIN_SCENE) as PackedScene
	if scene == null:
		push_error("Cannot load %s" % MAIN_SCENE)
		return
	if _quit_when_loaded:
		get_tree().quit()
		return
	StartupTrace.mark("main_loaded")
	get_tree().change_scene_to_node(scene.instantiate())


func _notification(what: int) -> void:
	if what == NOTIFICATION_WM_CLOSE_REQUEST:
		_close()


func _close() -> void:
	if _requested:
		_quit_when_loaded = true
		Core.hide_windows()
	else:
		get_tree().quit()


## The window memory that restored the window at launch, once; null after
## (or when the app did not start here: tests put `Main` in their own scene).
static func take_window_memory() -> WindowMemory:
	var memory: WindowMemory = _window_memory
	_window_memory = null
	return memory


## Whether the theme was built at launch (once).
static func take_themed() -> bool:
	var themed: bool = _themed
	_themed = false
	return themed


## When the loading line started (msec ticks), so `Main`'s goes on from
## there; -1 after the first call or without a launch here.
static func take_line_started() -> int:
	var started: int = _line_started
	_line_started = -1
	return started


## The frame the tabs' spinners reached (once), so `Main`'s go on from there.
static func take_spin_frame() -> int:
	var frame: int = _spin_frame
	_spin_frame = 0
	return frame


## The saved tabs as the tab bar will show them: `[title, icon, host chip]`
## for each that will open (a repository, an app page), and which is shown;
## none when Home alone is saved (it fills the window).
static func saved_tabs() -> Dictionary:
	var tabs: Array[Array] = []
	var shown: int = -1
	var saved: Array[Dictionary] = Core.saved_tabs()
	var active: int = Core.saved_active_tab()
	for i: int in saved.size():
		var entry: Dictionary = saved[i]
		var tab: Array = []
		if entry.has("page"):
			var page: Array = PAGES.get(String(entry["page"]), [])
			if not page.is_empty():
				tab = [page[0], page[1], ""]
		else:
			var path: String = String(entry.get("path", ""))
			if PendingTab.comes_back(path):
				tab = [PendingTab.title_of(path), &"", PendingTab.host_of(path)]
		if tab.is_empty():
			continue
		if i == active:
			shown = tabs.size()
		tabs.append(tab)
	if tabs.size() == 1 and String(tabs[0][1]) == "Home":
		tabs.clear()
		shown = -1
	return {"tabs": tabs, "shown": shown}


## The shell's rows as `main.tscn` lays them out (same theme variations).
func _build() -> void:
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	var layout: VBoxContainer = VBoxContainer.new()
	layout.theme_type_variation = &"ShellLayout"
	add_child(layout)

	var menu_strip: PanelContainer = PanelContainer.new()
	menu_strip.theme_type_variation = &"MenuStrip"
	layout.add_child(menu_strip)
	_menu_bar.prefer_global_menu = true
	_menu_bar.flat = true
	# Nothing to open until the real menus are in.
	_menu_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_menu_bar.focus_mode = Control.FOCUS_NONE
	var title_row: TitleRow = TitleRow.new()
	title_row.close_requested.connect(_close)
	title_row.add_child(_menu_bar)
	menu_strip.add_child(title_row)
	for i: int in MENU_TITLES.size():
		var popup: PopupMenu = PopupMenu.new()
		popup.name = MENU_TITLES[i]
		_menu_bar.add_child(popup)
		_menu_bar.set_menu_title(i, tr(MENU_TITLES[i]))
	menu_strip.visible = not _menu_bar.is_native_menu()

	var saved: Dictionary = saved_tabs()
	var tab_strip: PanelContainer = PanelContainer.new()
	tab_strip.theme_type_variation = &"TabStrip"
	tab_strip.visible = not (saved["tabs"] as Array).is_empty()
	layout.add_child(tab_strip)
	var row: HBoxContainer = HBoxContainer.new()
	tab_strip.add_child(row)
	_tabs.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_tabs.focus_mode = Control.FOCUS_NONE
	# As main.tscn's: the close buttons count in each tab's width.
	_tabs.tab_close_display_policy = TabBar.CLOSE_BUTTON_SHOW_ALWAYS
	_tabs.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(_tabs)
	var add: Button = Button.new()
	add.theme_type_variation = &"ToolbarButton"
	add.focus_mode = Control.FOCUS_NONE
	add.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add.icon = AppTheme.icon(&"Add")
	row.add_child(add)
	var spacer: Control = Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	spacer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_child(spacer)
	row.resized.connect(_fit_tabs.bind(row, add, spacer))
	_add_tabs(saved)

	var content: Control = Control.new()
	content.size_flags_vertical = Control.SIZE_EXPAND_FILL
	content.mouse_filter = Control.MOUSE_FILTER_IGNORE
	layout.add_child(content)
	content.add_child(_line)
	var shown: int = int(saved["shown"])
	var title: String = tr("Home")
	if shown >= 0:
		title = _tabs.get_tab_title(shown)
	get_window().title = "%s - gitbello %s" % [title, Core.core_version()]


## The saved tabs (`saved_tabs`), a repository's with the spinner.
func _add_tabs(saved: Dictionary) -> void:
	for tab: Array in saved["tabs"]:
		var icon_name: StringName = tab[1]
		_tabs.add_tab(String(tab[0]) if icon_name.is_empty() else tr(String(tab[0])),
				null if icon_name.is_empty() else AppTheme.icon(icon_name))
		var index: int = _tabs.tab_count - 1
		# A key of its own for the bar's spinner (the real tab's node later):
		# only a repository's tab has one.
		_tabs.set_tab_metadata(index, index if icon_name.is_empty() else -1)
		if not String(tab[2]).is_empty():
			_tabs.set_host(index, String(tab[2]))
	if int(saved["shown"]) >= 0:
		_tabs.current_tab = int(saved["shown"])
	_show_spinners()


## Turns the repository tabs' spinners by a frame.
func _spin() -> void:
	_spin_frame = (_spin_frame + 1) % AppTheme.SPINNER_FRAMES
	_show_spinners()


func _show_spinners() -> void:
	var frame: Texture2D = AppTheme.spinner(_spin_frame, ThemeManager.light)
	for index: int in _tabs.tab_count:
		if int(_tabs.get_tab_metadata(index)) >= 0:
			_tabs.set_spinner(index, frame)


## As `Main._fit_tabs`: the tab bar gets the tabs' own width and the spacer
## the rest (+ right after the last tab), until the tabs overflow.
func _fit_tabs(row: HBoxContainer, add: Button, spacer: Control) -> void:
	_tabs.clip_tabs = false
	var natural: float = _tabs.get_minimum_size().x + 1.0
	_tabs.clip_tabs = true
	var room: float = row.size.x - add.get_combined_minimum_size().x \
			- 2.0 * float(row.get_theme_constant(&"separation"))
	spacer.visible = natural <= room
	_tabs.size_flags_stretch_ratio = natural
	spacer.size_flags_stretch_ratio = maxf(room - natural, 1.0)
