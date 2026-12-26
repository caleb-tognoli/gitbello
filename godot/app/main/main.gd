class_name Main
extends PanelContainer
## App shell (UX.md): the menu bar, the tabs (one per repository, its
## worktrees are chips inside it, and the app's own pages: Home, when no tab is
## open or in the Home tab the + opens, Activity and the Git log), toasts
## and the command palette. Every user operation is an action in `Actions`.

const MIN_WINDOW_SIZE: Vector2i = Vector2i(960, 600)
const REPO_ARG: String = "--repo="
const REPO_TAB: PackedScene = preload("res://app/repo_tab/repo_tab.tscn")
## The windows and pages that load on first use (docs/STARTUP.md): named
## here only by path, so loading this script does not compile theirs (about
## 0.4 s of an exported build's launch). Their accessors return them untyped.
const LATER: Dictionary[StringName, String] = {
	&"settings": "res://app/settings/settings_window.gd",
	&"remotes": "res://app/manage/remotes_dialog.gd",
	&"tags": "res://app/manage/tags_dialog.gd",
	&"cleanup": "res://app/manage/cleanup_dialog.gd",
	&"operation_log": "res://app/manage/operation_log_dialog.gd",
	&"ignore_rules": "res://app/manage/ignore_rules_dialog.gd",
	&"folded_files": "res://app/manage/folded_files_dialog.gd",
	&"fold_file": "res://app/manage/fold_file_form.gd",
	&"profiles": "res://app/profiles/commit_profiles_dialog.gd",
	&"profile_toasts": "res://app/profiles/profile_undo_toasts.gd",
	&"about": "res://app/main/about_dialog.gd",
	&"activity": "res://app/activity/activity_page.tscn",
	&"git_log": "res://app/git_log/git_log_page.tscn",
}
## How long a row chosen on Activity, or a missing worktree on Home, waits for a tab that is still opening.
const ACTIVITY_OPEN_WAIT_MSEC: int = 5000
## At launch, how long a restored tab may take to show its status (and
## history) before the next saved tab opens anyway.
const READY_WAIT_SEC: float = 3.0
## Worktree chips Ctrl+1 … Ctrl+9 select.
const CHIP_SHORTCUTS: int = 9
## Alt+1 … Alt+7 show the switch's first … seventh view.
const VIEW_SHORTCUTS: int = 7
## Branches Repository → Fast-forward ▸ lists one by one (All covers the rest).
const FAST_FORWARD_ROWS: int = 15
## Repositories File → Open recent lists.
const RECENT_MENU: int = 12
## What an SSH tab can't do at all (docs/SSH.md), greyed "On an SSH host":
## the folder isn't on this computer.
const SSH_LOCAL_ONLY: Array[StringName] = [&"repo.show_in_file_manager", &"worktree.show_in_file_manager",
	&"tab.show_in_file_manager", &"tree.show_folder", &"changes.show_file", &"diff.show_file", &"search.show_file",
	&"definition.show_file"]
## Why Show in file manager is greyed on a deleted file.
const NOT_ON_DISK: String = "The file isn't in the working copy"
## While an SSH tab's host can't be reached, the actions of these families
## are greyed "Disconnected from <host>"…
const SSH_HOST_FAMILIES: PackedStringArray = ["repo.", "worktree.", "branch.", "commit.", "changes.",
	"history.", "shelf.", "tag.", "remote.", "search.", "compare.", "file_history.", "blame.",
	"line_history.", "definition.", "conflict.", "stack.", "sync.", "operation.", "oplog.", "folded.", "tree.", "diff.",
	"image.", "files.open", "edit.undo", "edit.operation_log"]
## … except those that only show, select, move or copy what is shown, or
## work without the host.
const SSH_OFFLINE_WORDS: PackedStringArray = ["copy", "open_terminal", "next", "previous", "select",
	"collapse", "expand", "toggle", "find", "close", "focus", "cycle_mode", "compact", "detailed",
	"clone", "add_existing", "scan", "create", "init", "open_ssh", "rows", "refresh"]
## Where Help → What's new and Report an issue go.
const PROJECT_URL: String = "https://github.com/caleb-tognoli/gitbello"
## Why a worktree can't land, by `RepoSession.land_info`'s block.
const LAND_BLOCKS: Dictionary[String, String] = {
	"missing": "Worktree folder is missing",
	"detached": "No branch checked out",
	"operation": "Finish what is in progress there first",
	"merged": "Already merged",
	"no_target": "No other branches",
}

var _pages: Array[RepoTab] = []
var _current: int = -1
## Set while tabs change without the user leaving one (a tab closing, two
## merging, a switch taken back): no unsaved edits question.
var _quiet_tabs: bool = false
var _feedback: Feedback = Feedback.new()
## What became of files on SSH hosts opened in apps (docs/SSH.md).
var _copy_toasts: HostCopyToasts = HostCopyToasts.new()
## Asks about unsaved edits before tabs close or the app quits.
var _unsaved: UnsavedEdits = UnsavedEdits.new()
## Sign-in and passphrase prompts (docs/ASKPASS.md).
var _prompts: Prompts = Prompts.new()
## The window's place and size across launches; null when another scene
## holds this Main (tests, screenshot scripts).
var _window_memory: WindowMemory = null
var _library: LibraryOps = LibraryOps.new()
## The app's own pages a tab can hold, by kind (`add_page_kind`).
var _kinds: Dictionary[StringName, TabPage] = {}
## Set while saved tabs open: they keep their saved order and are saved once.
var _restoring: bool = false
## Saved repository tabs not opened yet (`PendingTab`), in tab order.
var _pending: Array[PendingTab] = []
var _pending_queued: bool = false
## Whether the first pending tab has opened: until then, choosing one waits
## for the window's first frame like the rest.
var _pending_started: bool = false
## Whether the shown pending tab (opened first) has been traced
## (`StartupTrace`).
var _traced_tab: bool = false
## `LATER`'s nodes made so far, by id (`_later`).
var _made: Dictionary[StringName, Node] = {}
## The Activity tab's page until Activity loads into it (`activity`).
var _activity_host: Control = Control.new()
## The Git log tab's page until the Git log loads into it (`git_log`).
var _git_log_host: Control = Control.new()
## Clear log…'s question, made on first use.
var _clear_form: FormDialog = null
## Spins the busy tabs' icons.
var _spinner: Timer = Timer.new()
var _spin_frame: int = 0
var _fit_queued: bool = false
## What this launch and later ones ask to open.
var _open_requests: OpenRequests = OpenRequests.new()
## What Reopen closed tab brings back.
var _closed: ClosedTabs = ClosedTabs.new()
## The tab a tab's menu was opened on, while that menu fills and runs (the
## tab actions act on it, else on the shown tab).
var _menu_tab: Control = null
## A tab's menu, and the menu of the empty space after the tabs.
var _tab_menu: ActionMenu = ActionMenu.new()

@onready var _menu_strip: Control = %MenuStrip
@onready var _menu_bar: AppMenuBar = %MenuBar
@onready var _title_row: TitleRow = %TitleRow
@onready var _tab_strip: Control = %TabStrip
@onready var _tab_row: HBoxContainer = %TabRow
@onready var _tabs: RepoTabBar = %Tabs
@onready var _add_button: Button = %AddButton
@onready var _tab_spacer: Control = %TabSpacer
@onready var _content: Control = %Content
@onready var _home: Home = %Home
@onready var _toasts: Toasts = %Toasts
@onready var _palette: CommandPalette = %Palette


func _ready() -> void:
	var window: Window = get_window()
	StartupTrace.mark("main_start")
	# Closing the window asks about unsaved edits first (`request_quit`).
	get_tree().auto_accept_quit = false
	window.min_size = MIN_WINDOW_SIZE
	# Launched through `Boot`, the window is placed and the theme built.
	var launched: WindowMemory = Boot.take_window_memory()
	if launched != null:
		_window_memory = launched
	elif get_tree().current_scene == self:
		# The frame hooked first: `WindowMemory` corrects its place for it.
		TitleRow.apply_border(window)
		_window_memory = WindowMemory.new()
		_window_memory.restore(window)
		StartupTrace.hide_window(window)
	# The title row changes the window's border only in the app's own window.
	TitleRow.owns_window = _window_memory != null
	window.content_scale_factor = ThemeManager.ui_scale(window)
	ThemeManager.min_window = MIN_WINDOW_SIZE
	ThemeManager.fit_min_size(window)
	if not Boot.take_themed():
		ThemeManager.apply(self)
	ThemeManager.install_rounded_corners(get_tree())
	TooltipCard.install(get_tree())
	AutoScroll.install(get_tree())
	CaretBlink.install(get_tree())
	DiffView.jump_runner = func(jump: Callable) -> void:
		if current_view() != null:
			current_view().steps.run(jump)
		else:
			jump.call()
	if DisplayServer.has_method(&"set_system_theme_change_callback"):
		DisplayServer.set_system_theme_change_callback(_on_system_theme_changed)
	window.files_dropped.connect(_on_files_dropped)
	window.dpi_changed.connect(func() -> void: ThemeManager.apply_scale(window))

	_feedback.name = "Feedback"
	_feedback.toasts = _toasts
	_copy_toasts.toasts = _toasts
	_unsaved.name = "UnsavedEdits"
	_unsaved.feedback = _feedback
	add_child(_unsaved)
	add_child(_copy_toasts)
	_feedback.busy_changed.connect(func(_session: RepoSession) -> void: _update_tab_icons())
	add_child(_feedback)
	_library.name = "Library"
	_library.toasts = _toasts
	_library.is_open = func(path: String) -> bool: return page_for(path) != null
	_library.close_repo = func(path: String) -> void:
		var page: RepoTab = page_for(path)
		if page != null:
			close_tab(_tab_of(page))
	add_child(_library)
	_library.open_requested.connect(_open_from_home)
	_library.clone_finished.connect(_on_clone_finished)
	_home.ops = _library
	_home.is_open = _library.is_open
	_home.chosen.connect(_open_from_home)
	_home.chosen_in_background.connect(func(path: String) -> void: open_repo(path, true))
	_home.worktree_chosen.connect(_open_home_worktree)
	# The loading shell's tab spinners go on turning from where they were.
	_spin_frame = Boot.take_spin_frame()
	_spinner.wait_time = AppTheme.SPINNER_SECONDS
	_spinner.timeout.connect(func() -> void:
		_spin_frame = (_spin_frame + 1) % AppTheme.SPINNER_FRAMES
		_update_tab_icons())
	add_child(_spinner)
	_apply_theme()
	_palette.dynamic_entries = _palette_entries
	_palette.file_entries = _palette_file_entries
	_palette.recent_file_entries = _palette_recent_files
	_palette.search_entry = _palette_search_entry
	_prompts.name = "Prompts"
	add_child(_prompts)
	_toasts.fix_provider = _error_fixes
	_toasts.message_provider = _error_message
	_toasts.error_filter = _error_handled_elsewhere

	var home_page: TabPage = TabPage.new(&"home", "Home", &"Home", _home)
	home_page.fills_window = true
	home_page.shown = _home.focus_filter
	add_page_kind(home_page)
	for host: Control in [_activity_host, _git_log_host]:
		host.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		host.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_content.add_child(host)
	var activity_page: TabPage = TabPage.new(&"activity", "Activity", &"Clock", _activity_host)
	activity_page.shown = func() -> void: activity().on_shown()
	activity_page.tile = true
	add_page_kind(activity_page)
	var git_log_page: TabPage = TabPage.new(&"git_log", "Git log", &"Terminal", _git_log_host)
	git_log_page.shown = func() -> void: git_log().on_shown()
	git_log_page.tile = true
	add_page_kind(git_log_page)
	_toasts.log_opener = show_in_git_log
	_home.view_chosen.connect(open_page)
	_tabs.card_for = _tab_card
	_tabs.tab_changed.connect(_on_tab_changed)
	_tabs.tab_close_pressed.connect(close_tab)
	_tabs.tab_middle_clicked.connect(close_tab)
	_tabs.tab_rmb_clicked.connect(func(index: int) -> void:
		open_tab_menu(index, _tabs.get_screen_position() + _tabs.get_local_mouse_position()))
	_tabs.active_tab_rearranged.connect(_on_tab_rearranged)
	_tab_spacer.gui_input.connect(_on_tab_row_input)
	_tab_strip.gui_input.connect(_on_tab_row_input)
	_title_row.tab_caption = _tab_spacer
	_tab_menu.name = "TabMenu"
	add_child(_tab_menu)
	_tab_row.resized.connect(_queue_fit_tabs)
	_add_button.icon = AppTheme.icon(&"Add")
	_add_button.pressed.connect(func() -> void: Actions.run_action(&"home.open"))
	_register_actions()
	_home.refresh_texts()
	_update_localized_actions()
	_menu_bar.dynamic_menus["Open recent"] = _recent_entries
	Actions.set_checked(&"files.show_ignored", func() -> bool: return Core.files_show_ignored())
	Actions.set_checked(&"diff.toggle_minimap", func() -> bool: return Core.diff_minimap())
	# Checked while whitespace changes show (the setting hides them).
	Actions.set_checked(&"diff.ignore_whitespace", func() -> bool: return not Core.diff_ignore_whitespace())
	Actions.set_checked(&"history.compact_rows", func() -> bool: return Core.history_compact(), true)
	Actions.set_checked(&"history.detailed_rows", func() -> bool: return not Core.history_compact(), true)
	Actions.set_checked(&"history.toggle_graph", func() -> bool: return Core.history_graph())
	Actions.set_checked(&"history.show_all", func() -> bool: return not Core.history_only_matches(), true)
	Actions.set_checked(&"history.show_matches", func() -> bool: return Core.history_only_matches(), true)
	Actions.set_checked(&"history.all_files", func() -> bool: return Core.history_all_files())
	Actions.set_checked(&"compare.all_files", func() -> bool: return Core.compare_all_files())
	Actions.set_checked(&"shelf.all_files", func() -> bool: return Core.shelf_all_files())
	Actions.set_checked(&"changes.all_files", func() -> bool: return Core.changes_all_files())
	var all_branches: Callable = func() -> bool:
		var page: RepoTab = current_page()
		return page != null and page.session != null and page.session.is_ready() \
				and bool(page.session.history_info().get("all_branches", false))
	Actions.set_checked(&"history.all_branches", all_branches, true)
	Actions.set_checked(&"history.current_branch", func() -> bool:
		return current_page() != null and not all_branches.call(), true)
	Actions.set_checked(&"diff.toggle_whole_file", func() -> bool:
		var panel: DiffPanel = _shown_diff_panel()
		return panel != null and panel.whole_file_button().button_pressed)
	# Why some menu items are greyed.
	for entry: Array in [[&"diff.copy", "Select text"], [&"diff.select_all", "Select a file"],
			[&"diff.toggle_whole_file", "Select a file"]]:
		Actions.get_action(entry[0]).reason = _says(entry[1])
	# The operation's actions apply only while a merge, rebase or cherry-pick
	# is in progress (Abort is enabled exactly then).
	for id: StringName in [&"operation.continue", &"operation.open_resolver", &"operation.abort",
			&"operation.skip"]:
		Actions.set_visible(id, func() -> bool: return Actions.is_enabled(&"operation.abort"))
	_menu_strip.visible = not _menu_bar.is_native_menu()
	_title_row.close_requested.connect(request_quit)

	if not L10n.runtime_error(Core.start_error()).is_empty():
		_toasts.show_toast("gitbello cannot run git", L10n.runtime_error(Core.start_error()))
	if not L10n.config_error(Core.config_warning()).is_empty():
		_toasts.show_toast("Settings file ignored", L10n.config_error(Core.config_warning()))
	if not Core.library_warning().is_empty():
		_toasts.show_toast("Repository list reset", L10n.config_error(Core.library_warning()))
	Core.library_changed.connect(func(error: String) -> void:
		if not error.is_empty():
			_toasts.show_toast("Cannot save the repository list", L10n.config_error(error)))
	Core.open_with_failed.connect(func(error: String) -> void: _toasts.show_toast("Cannot open the file", error))
	_restore_tabs()
	_open_requests.name = "OpenRequests"
	_open_requests.open_repo = open_repo
	_open_requests.is_held = func() -> bool: return UnsavedEdits.any_asking(get_tree())
	add_child(_open_requests)
	var repo: String = repo_from_args(OS.get_cmdline_user_args())
	if not repo.is_empty():
		open_repo(repo)
	_update_view()
	_trace_startup()


## Marks the launch's steps for `cargo xtask bench-startup` (`StartupTrace`):
## the window's first frame; the shown tab's (`_trace_tab`) and every tab
## opened (`tabs_loaded`) follow.
func _trace_startup() -> void:
	if not StartupTrace.enabled():
		return
	StartupTrace.mark("main_ready")
	StartupTrace.mark_drawn("window_frame")
	var expected: Array[String] = ["window_frame"]
	var shown: PendingTab = _node_at(_tabs.current_tab) as PendingTab
	if shown != null:
		expected.append_array(["tab_status", "tab_ready"])
	StartupTrace.expect(expected)
	if _pending.is_empty():
		StartupTrace.mark("tabs_loaded")


## Marks `page`'s first status and, when it shows History, its first rows,
## and `tab_ready` once both are drawn.
func _trace_tab(page: RepoTab) -> void:
	if _traced_tab or not StartupTrace.enabled() or page == null or page.session == null:
		return
	_traced_tab = true
	var waits: Array[String] = ["tab_status"]
	if page.view == WorktreeView.View.HISTORY:
		waits.append("tab_history")
		StartupTrace.expect(["tab_history"])
	var arrived: Callable = func(label: String) -> void:
		waits.erase(label)
		StartupTrace.mark_drawn(label)
		if waits.is_empty():
			StartupTrace.mark_drawn("tab_ready")
	page.session.status_changed.connect(arrived.bind("tab_status"), CONNECT_ONE_SHOT)
	page.session.graph_loaded.connect(func(_rows: int, _error: String) -> void:
		arrived.call("tab_history"), CONNECT_ONE_SHOT)


func _exit_tree() -> void:
	get_tree().auto_accept_quit = true
	# Static, so they would outlive this window's lambdas. Only ours: a Main
	# freed after the next one started (smoke tests) must not clear its.
	if FolderHistory.opener.get_object() == self:
		FolderHistory.opener = Callable()
	if FolderHistory.file_source.get_object() == self:
		FolderHistory.file_source = Callable()
	if FolderHistory.lines_source.get_object() == self:
		FolderHistory.lines_source = Callable()
	if SearchIn.opener.get_object() == self:
		SearchIn.opener = Callable()
		SearchIn.file_source = Callable()
		SearchIn.scope_source = Callable()
		SearchIn.leaver = Callable()
	if OpenWith.target.get_object() == self:
		OpenWith.target = Callable()
		OpenWith.launcher = Callable()
		OpenWith.host_opener = Callable()
	if DiffView.jump_runner.get_object() == self:
		DiffView.jump_runner = Callable()
	if ActionRegistry.Action.gate.get_object() == self:
		ActionRegistry.set_gate(Callable())


func _notification(what: int) -> void:
	if what == NOTIFICATION_WM_CLOSE_REQUEST:
		request_quit()
	elif what == NOTIFICATION_WM_POSITION_CHANGED:
		if _window_memory != null:
			_window_memory.follow()
		# Moved to a screen of another DPI: scale to it.
		ThemeManager.apply_scale(get_window())
	elif what == NOTIFICATION_APPLICATION_FOCUS_IN:
		Core.mark_apps_stale()
		var active: RepoTab = current_page()
		if active != null and active.session != null:
			Core.focus_in(active.session)
		_sync_foreground()
	elif what == NOTIFICATION_APPLICATION_FOCUS_OUT:
		_sync_foreground()
		# A window being minimized may lose the focus first.
		get_tree().create_timer(0.5).timeout.connect(_sync_foreground)
		if Core.theme_choice() == "system":
			ThemeManager.refresh(self)
	elif what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_apply_theme()
		_update_tab_icons()
		_update_page_tabs()
	elif what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_update_localized_actions()
		_update_page_tabs()
		_update_view()
		for page: RepoTab in _pages:
			_on_page_state(page)


static func repo_from_args(args: PackedStringArray) -> String:
	for arg: String in args:
		if arg.begins_with(REPO_ARG):
			return arg.trim_prefix(REPO_ARG)
	return ""


# --- Tabs -------------------------------------------------------------------
# A tab holds a repository (`RepoTab`) or one of the app's own pages
# (`TabPage`: Home, Activity); its metadata is the page's node. `_pages` lists
# the repository tabs in tab-bar order.

## Registers one of the app's own pages; its node is already in the content
## area. Its tab opens with `open_page`.
func add_page_kind(page: TabPage) -> void:
	_kinds[page.kind] = page
	if page.tile:
		_home.add_view(page)
	page.node.visible = false


## The node tab `index` shows (a `RepoTab` or a page's node), or null.
func _node_at(index: int) -> Control:
	if index < 0 or index >= _tabs.tab_count:
		return null
	return _tabs.get_tab_metadata(index) as Control


## The tab showing `node`, or -1.
func _tab_of(node: Control) -> int:
	for i: int in _tabs.tab_count:
		if _tabs.get_tab_metadata(i) == node:
			return i
	return -1


## The page kind `node` belongs to, or null (a repository tab).
func _kind_of(node: Control) -> TabPage:
	for page: TabPage in _kinds.values():
		if page.node == node:
			return page
	return null


func _sync_pages() -> void:
	_pages.clear()
	for i: int in _tabs.tab_count:
		var page: RepoTab = _tabs.get_tab_metadata(i) as RepoTab
		if page != null:
			_pages.append(page)


## Adds a tab for `node` at `at` (the end when -1) without leaving the shown
## tab, unless it is the first.
func _insert_tab(node: Control, title: String, icon: Texture2D, at: int) -> void:
	_tabs.add_tab(title, icon)
	var index: int = _tabs.tab_count - 1
	_tabs.set_tab_metadata(index, node)
	if at >= 0 and at < index:
		# Moving a tab keeps the current one selected, without tab_changed.
		_tabs.move_tab(index, at)
	_sync_pages()


func _remove_tab(index: int) -> void:
	_quiet_tabs = true
	_tabs.remove_tab(index)
	_quiet_tabs = false
	_sync_pages()


## Where a new repository tab goes: the end, but before a Home tab sitting
## last (where + puts it), and in saved order while tabs are restored.
func _new_tab_index() -> int:
	var last: TabPage = _kind_of(_node_at(_tabs.tab_count - 1))
	if not _restoring and last != null and last.fills_window:
		return _tabs.tab_count - 1
	return _tabs.tab_count


func _add_page_tab(page: TabPage, at: int = -1) -> void:
	_insert_tab(page.node, tr(page.title), AppTheme.icon(page.icon), at)


## A page that fills the window (Home) goes back to doing so when its tab is
## the only one left.
func _collapse_tabs() -> void:
	if _tabs.tab_count != 1:
		return
	var only: TabPage = _kind_of(_node_at(0))
	if only != null and only.fills_window:
		_remove_tab(0)


## Opens `path` (a repository or one of its worktrees): focuses the tab of
## its repository and shows that worktree, or opens a new tab (at `at`, else
## `_new_tab_index`). With `background` (a middle click on Home) the shown
## tab stays shown: an open repository is left as it is, and Home filling the
## window becomes the Home tab.
func open_repo(path: String, background: bool = false, at: int = -1) -> RepoTab:
	for pending: PendingTab in _pending:
		if Paths.same(pending.path, path):
			if not background:
				_tabs.current_tab = _tab_of(pending)
			return _open_pending(pending)
	for open: RepoTab in _pages:
		if open.has_worktree(path):
			if not background:
				_tabs.current_tab = _tab_of(open)
				open.show_worktree(path)
			return open
	var session: RepoSession = Core.open_session(path)
	if session == null:
		_toasts.show_toast("Cannot open repository", L10n.runtime_error(Core.start_error()))
		return null
	for open: RepoTab in _pages:
		if open.view_for(session.repo_path()) != null:
			if not background:
				_tabs.current_tab = _tab_of(open)
				open.show_worktree(session.repo_path())
			return open
	# A new tab takes the focus as it sets up; one opened behind gives it back.
	var focus: Control = get_viewport().gui_get_focus_owner() if background else null
	var page: RepoTab = REPO_TAB.instantiate() as RepoTab
	page.feedback = _feedback
	_content.add_child(page)
	page.setup(session)
	page.state_changed.connect(_on_page_state.bind(page))
	page.notice.connect(func(title: String, message: String) -> void: _toasts.show_toast(title, message))
	page.front_requested.connect(func() -> void: _tabs.current_tab = _tab_of(page))
	if background:
		# Home filling the window gets its tab first, so it stays on screen.
		if _tabs.tab_count == 0:
			_add_page_tab(_kinds[&"home"])
		_insert_tab(page, page.title(), null, at if at >= 0 else _new_tab_index())
		_current = _tabs.current_tab
	else:
		_insert_tab(page, page.title(), null, at if at >= 0 else _new_tab_index())
		_tabs.current_tab = _tab_of(page)
	_on_page_state(page)
	_update_view()
	if is_instance_valid(focus) and focus.is_visible_in_tree():
		focus.grab_focus()
	_save_tabs()
	_home.queue_rebuild()
	return page


## Shows one of the app's own pages: focuses its tab, or opens one at the
## end. Home with no tab open fills the window instead.
func open_page(kind: StringName) -> void:
	var page: TabPage = _kinds[kind]
	if _tab_of(page.node) < 0 and not (page.fills_window and _tabs.tab_count == 0):
		_add_page_tab(page)
	var index: int = _tab_of(page.node)
	if index >= 0:
		_tabs.current_tab = index
	_current = _tabs.current_tab
	_update_view()
	_save_tabs()
	if page.shown.is_valid():
		page.shown.call()


## Shows Home: the whole window without tabs, else the Home tab (opened
## when needed). Its filter takes the keys.
func open_home() -> void:
	open_page(&"home")


func home() -> Home:
	return _home


func open_requests() -> OpenRequests:
	return _open_requests


## The Activity page (an `ActivityPage`), loaded the first time it is asked
## for, into its tab's page.
func activity() -> Variant:
	return _later(&"activity")


## The Git log's page (a `GitLogPage`), loaded the first time it is asked
## for, into its tab's page.
func git_log() -> Variant:
	return _later(&"git_log")


## Opens the Git log at run `id` (an error toast's Details).
func show_in_git_log(id: int) -> void:
	open_page(&"git_log")
	git_log().show_run(id)


## The Git log's page while its tab is shown, else null.
func _shown_git_log() -> Variant:
	return git_log() if shown_node() == _git_log_host else null


## Asks before Clear log…: what is forgotten does not come back.
func _confirm_clear_git_log() -> void:
	if _clear_form == null:
		_clear_form = (load("res://ui/form_dialog/form_dialog.tscn") as PackedScene).instantiate() as FormDialog
		add_child(_clear_form)
	_clear_form.begin("Clear Git log?", "Clear", func(_values: Dictionary) -> void: git_log().clear_log())
	_clear_form.narrow()
	_clear_form.add_note("Forgets every action listed, in all repositories. Your repositories don't change.")
	_clear_form.make_destructive()
	_clear_form.open()


func clear_git_log_form() -> FormDialog:
	return _clear_form


## `LATER`'s node `id`, made (and set up) the first time it is asked for.
func _later(id: StringName) -> Node:
	if _made.has(id):
		return _made[id]
	var loaded: Resource = load(LATER[id])
	var node: Node = (loaded as PackedScene).instantiate() if loaded is PackedScene else (loaded as Script).new() as Node
	_made[id] = node
	match id:
		&"activity":
			_activity_host.add_child(node)
			node.connect(&"open_requested", _open_activity_target)
			node.connect(&"copied", func() -> void: _toasts.show_success(tr("Copied")))
			return node
		&"git_log":
			_git_log_host.add_child(node)
			node.connect(&"open_requested", func(path: String) -> void: open_repo(path))
			return node
		&"profiles":
			var undo_toasts: Node = _later(&"profile_toasts")
			node.connect(&"undoable", Callable(undo_toasts, &"track"))
		&"profile_toasts":
			node.set(&"toasts", _toasts)
		&"fold_file":
			node.connect(&"failed", func(error: String) -> void:
				_toasts.show_toast("Cannot save Folded files", error))
	add_child(node)
	return node


## `LATER`'s node `id` if it is made, else null (what asks about it without
## needing it: an action's state).
func _made_or_null(id: StringName) -> Node:
	return _made.get(id, null)


## A row chosen on Activity opens where it lives: a commit on History, in a
## worktree that has its branch; uncommitted work on its worktree's Changes;
## a shelf in Shelves. A tab still opening gets a moment to read its
## worktrees and shelves.
func _open_activity_target(target: Dictionary) -> void:
	var worktree: String = String(target.get("worktree", ""))
	var page: RepoTab = open_repo(worktree if not worktree.is_empty() else String(target["repo"]))
	if page == null:
		return
	var deadline: int = Time.get_ticks_msec() + ACTIVITY_OPEN_WAIT_MSEC
	var branch: String = String(target.get("branch", ""))
	if worktree.is_empty() and not branch.is_empty():
		while is_instance_valid(page) and page.worktrees().is_empty() and Time.get_ticks_msec() < deadline:
			await get_tree().process_frame
		if not is_instance_valid(page):
			return
		for wt: Dictionary in page.worktrees():
			if String(wt.get("branch", "")) == branch and not bool(wt.get("bare", false)):
				page.show_worktree(String(wt["path"]))
				break
	var view: WorktreeView = page.active_view()
	if view == null:
		return
	match String(target["kind"]):
		"changes":
			view.show_view(WorktreeView.View.CHANGES)
		"commit":
			view.show_in_history(String(target["oid"]), false)
		"shelf":
			while is_instance_valid(view) and (view.session == null or view.session.shelves().is_empty()) \
					and Time.get_ticks_msec() < deadline:
				await get_tree().process_frame
			if is_instance_valid(view) and view.session != null and not view.session.shelves().is_empty():
				view.show_view(WorktreeView.View.SHELVES)
				view.changes().shelf_band().select_shelf(String(target["oid"]))


func library_ops() -> LibraryOps:
	return _library


func has_home_tab() -> bool:
	return _tab_of(_home) >= 0


## Whether Home is what the window shows now.
func home_shown() -> bool:
	return _tabs.tab_count == 0 or _node_at(_tabs.current_tab) == _home


## Whether the tab of page `kind` is open.
func has_page_tab(kind: StringName) -> bool:
	return _kinds.has(kind) and _tab_of(_kinds[kind].node) >= 0


## The node of the tab shown now (a `RepoTab` or a page's node), or null.
func shown_node() -> Control:
	return _node_at(_tabs.current_tab)


## A repository chosen on Home (or added from it) opens in place of the Home
## tab; one already open is focused and the Home tab closes.
func _open_from_home(path: String) -> void:
	var at: int = -1
	if home_shown() and has_home_tab():
		at = _tab_of(_home)
		_remove_tab(at)
	open_repo(path, false, at)


## A linked worktree chosen on a card of Home. One whose folder is missing
## shows its missing panel, once the repository's tab has read its worktrees.
func _open_home_worktree(repo: String, worktree: Dictionary) -> void:
	var path: String = String(worktree["path"])
	if not bool(worktree["missing"]):
		_open_from_home(path)
		return
	_open_from_home(repo)
	var page: RepoTab = page_for(repo)
	var deadline: int = Time.get_ticks_msec() + ACTIVITY_OPEN_WAIT_MSEC
	while is_instance_valid(page) and page.worktrees().is_empty() and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if is_instance_valid(page) and not page.worktrees().is_empty():
		page.show_worktree(path)


## A finished clone opens if Home is on screen; else a toast offers it.
func _on_clone_finished(path: String) -> void:
	if home_shown():
		_open_from_home(path)
		return
	var shown: String = path.replace("\\", "/").get_file()
	_toasts.show_success(tr("Cloned %s") % shown, func() -> void: open_repo(path), "Open")


## Closes tab `index` (a tab-bar index), after asking about its unsaved edits.
func close_tab(index: int) -> void:
	var node: Control = _node_at(index)
	if node != null:
		var nodes: Array[Control] = [node]
		close_tabs(nodes)


## Closes the tabs showing `nodes`, in order, as one entry of Reopen closed
## tab, after one question about the unsaved edits in all of them; Cancel
## closes none. `done` runs once every tab is closed.
func close_tabs(nodes: Array[Control], done: Callable = Callable()) -> void:
	var pages: Array[RepoTab] = []
	for node: Control in nodes:
		if node is RepoTab:
			pages.append(node as RepoTab)
	_leave_pages(pages, _close_now.bind(nodes, done))


func _close_now(nodes: Array[Control], done: Callable) -> void:
	var entry: Array = _closed.begin()
	var shown: Control = _node_at(_tabs.current_tab)
	for item: Variant in nodes:
		var index: int = _tab_of(item as Control) if is_instance_valid(item) else -1
		if index >= 0:
			ClosedTabs.add(entry, _closed_record(index, item == shown))
			_close_node(item as Control, index)
	if done.is_valid():
		done.call()


## Runs `proceed` once nothing typed in `pages`' worktrees is left unsaved:
## one question about all their files, then one about each inline reword in
## History, shown first.
func _leave_pages(pages: Array[RepoTab], proceed: Callable) -> void:
	var sessions: Array[RepoSession] = []
	for page: RepoTab in pages:
		sessions.append_array(page.sessions())
	_unsaved.leave(sessions, _leave_rewords.bind(pages, proceed))


func _leave_rewords(pages: Array[RepoTab], proceed: Callable) -> void:
	for page: RepoTab in pages:
		var view: WorktreeView = page.reword_view()
		if view == null:
			continue
		if page != current_page():
			_tabs.current_tab = _tab_of(page)
		if view != page.active_view():
			page.show_worktree(view.worktree_path())
		view.leave_reword(_leave_rewords.bind(pages, proceed))
		return
	proceed.call()


## What Reopen closed tab needs to bring tab `index` back.
func _closed_record(index: int, shown: bool) -> Dictionary:
	var node: Control = _node_at(index)
	var path: String = ""
	if node is PendingTab:
		path = (node as PendingTab).path
	elif node is RepoTab:
		path = (node as RepoTab).repo_path()
	var kind: TabPage = _kind_of(node)
	if not path.is_empty():
		return {"path": path, "index": index, "current": shown}
	if kind != null:
		return {"page": kind.kind, "index": index, "current": shown}
	return {}


func _close_node(node: Control, index: int) -> void:
	var page: RepoTab = node as RepoTab
	if page != null:
		page.close_all()
		page.queue_free()
	var pending: PendingTab = node as PendingTab
	if pending != null:
		_pending.erase(pending)
		pending.queue_free()
	_remove_tab(index)
	_collapse_tabs()
	_current = _tabs.current_tab if _tabs.tab_count > 0 else -1
	_update_view()
	_save_tabs()
	if page != null:
		_home.queue_rebuild()


## Whether the tab `record` (`ClosedTabs`) names is still closed.
func _is_closed(record: Dictionary) -> bool:
	if record.has("page"):
		var page: TabPage = _kinds.get(StringName(record["page"])) as TabPage
		return page != null and _tab_of(page.node) < 0 and not (page.fills_window and _tabs.tab_count == 0)
	var path: String = String(record.get("path", ""))
	for pending: PendingTab in _pending:
		if Paths.same(pending.path, path):
			return false
	for open: RepoTab in _pages:
		if open.has_worktree(path) or Paths.same(open.repo_path(), path):
			return false
	return not path.is_empty()


## Brings back the tabs of the last close still closed, each where it was,
## and shows the one that was shown (else the last brought back).
func reopen_closed_tab() -> void:
	var records: Array[Dictionary] = _closed.take(_is_closed)
	var shown: Control = null
	for record: Dictionary in records:
		var at: int = mini(int(record.get("index", -1)), _tabs.tab_count)
		var node: Control = null
		if record.has("page"):
			var page: TabPage = _kinds[StringName(record["page"])]
			_add_page_tab(page, at)
			node = page.node
		else:
			node = open_repo(String(record["path"]), false, at)
		if node != null and (shown == null or bool(record.get("current", false))):
			shown = node
	if shown != null and _tab_of(shown) >= 0:
		_tabs.current_tab = _tab_of(shown)
	_current = _tabs.current_tab
	_update_view()
	_save_tabs()


## The tab the tab actions act on: the one whose menu is open, else the
## shown one.
func _tab_target() -> Control:
	return _menu_tab if is_instance_valid(_menu_tab) and _tab_of(_menu_tab) >= 0 else _node_at(_tabs.current_tab)


## The folder of the tab the tab actions act on: its shown worktree, or ""
## for a page.
func _tab_folder() -> String:
	var node: Control = _tab_target()
	if node is PendingTab:
		return (node as PendingTab).path
	var page: RepoTab = node as RepoTab
	if page == null:
		return ""
	return page.shown_path() if not page.shown_path().is_empty() else page.repo_path()


## Opens tab `index`'s menu at screen position `at`.
func open_tab_menu(index: int, at: Vector2) -> void:
	var node: Control = _node_at(index)
	if node == null:
		return
	var scope: Callable = func(body: Callable) -> Variant:
		var before: Control = _menu_tab
		_menu_tab = node
		var result: Variant = body.call()
		_menu_tab = before
		return result
	_open_tab_menu(Menus.git_log_tab() if node == _git_log_host else Menus.repo_tab(), at, scope)


## Opens the menu of the empty space after the tabs at screen position `at`.
func open_tab_row_menu(at: Vector2) -> void:
	_open_tab_menu(Menus.tab_row(), at, Callable())


func _open_tab_menu(entries: Array, at: Vector2, scope: Callable) -> void:
	_tab_menu.scope = scope
	_tab_menu.label_overrides = {&"tab.close": tr("Close")}
	var count: int = int(scope.call(func() -> int: return _tab_menu.fill(entries))) if scope.is_valid() \
			else _tab_menu.fill(entries)
	if count > 0:
		_tab_menu.open_at(at)


func tab_menu() -> ActionMenu:
	return _tab_menu


## A right-click in the empty space after the tabs (or the strip's edge
## beside it) opens its menu; on gitbello's title row a left drag or
## double-click there acts as on the title bar (`TitleRow.caption_input`).
func _on_tab_row_input(event: InputEvent) -> void:
	var button: InputEventMouseButton = event as InputEventMouseButton
	if button == null or not button.pressed or not _tab_spacer.visible:
		return
	if button.global_position.x < _tab_spacer.global_position.x:
		return
	if button.button_index == MOUSE_BUTTON_RIGHT:
		accept_event()
		open_tab_row_menu(_tab_spacer.get_screen_position() + button.global_position - _tab_spacer.global_position)
	elif button.button_index == MOUSE_BUTTON_LEFT and _title_row.caption_input(button):
		accept_event()


## Repository tabs open.
func tab_count() -> int:
	return _pages.size()


## The `index`th repository tab, in tab-bar order.
func page_at(index: int) -> RepoTab:
	return _pages[index]


func current_page() -> RepoTab:
	return _node_at(_tabs.current_tab) as RepoTab


## The selected worktree's view in the current tab, or null.
func current_view() -> WorktreeView:
	var page: RepoTab = current_page()
	return page.active_view() if page != null else null


func tab_bar() -> RepoTabBar:
	return _tabs


func menu_bar() -> AppMenuBar:
	return _menu_bar


func title_row() -> TitleRow:
	return _title_row


func toasts() -> Toasts:
	return _toasts


func about_dialog() -> Variant:
	return _later(&"about")


## The sign-in and passphrase prompts' dialog and queue.
func prompts() -> Prompts:
	return _prompts


## The question before tabs close and the app quits, for tests.
func unsaved() -> UnsavedEdits:
	return _unsaved


func feedback() -> Feedback:
	return _feedback


func palette() -> CommandPalette:
	return _palette


func remotes_dialog() -> Variant:
	return _later(&"remotes")


func tags_dialog() -> Variant:
	return _later(&"tags")


func cleanup_dialog() -> Variant:
	return _later(&"cleanup")


func operation_log_dialog() -> Variant:
	return _later(&"operation_log")


func ignore_rules_dialog() -> Variant:
	return _later(&"ignore_rules")


func folded_files_dialog() -> Variant:
	return _later(&"folded_files")


func fold_file_form() -> Variant:
	return _later(&"fold_file")


func profiles_dialog() -> Variant:
	return _later(&"profiles")


func profile_toasts() -> Variant:
	return _later(&"profile_toasts")


## The tab of repository or worktree `repo_path` (a session key), or null.
func page_for(repo_path: String) -> RepoTab:
	for p: RepoTab in _pages:
		if p.view_for(repo_path) != null or p.has_worktree(repo_path):
			return p
	return null


## Saved tabs are, in order, the selected worktree of each repository and the
## app's own pages by kind. A repository's tab opens after the window's first
## frame (`PendingTab`), the shown one first; tabs saved by older versions may be several
## worktrees of one repository, which open as chips of one tab (see
## `_merge_duplicates`).
func _restore_tabs() -> void:
	_pending_started = false
	var line_started: int = Boot.take_line_started()
	var saved: Array[Dictionary] = Core.saved_tabs()
	var active: int = Core.saved_active_tab()
	var shown: Control = null
	_restoring = true
	for i: int in saved.size():
		var entry: Dictionary = saved[i]
		var node: Control = null
		if entry.has("page"):
			var page: TabPage = _kinds.get(StringName(String(entry["page"])), null)
			if page != null and _tab_of(page.node) < 0:
				_add_page_tab(page)
				node = page.node
		elif PendingTab.comes_back(String(entry.get("path", ""))):
			node = _add_pending(String(entry["path"]), line_started)
		if i == active:
			shown = node
	_restoring = false
	_collapse_tabs()
	if shown != null and _tab_of(shown) >= 0:
		_tabs.current_tab = _tab_of(shown)
	_current = _tabs.current_tab if _tabs.tab_count > 0 else -1
	_update_view()
	_update_tab_icons()
	_save_tabs()
	_open_pending_later()


## A saved repository's tab, opened later (`_open_next_pending`).
func _add_pending(path: String, line_started: int) -> PendingTab:
	var pending: PendingTab = PendingTab.new(path, line_started)
	pending.visible = false
	_content.add_child(pending)
	_pending.append(pending)
	_insert_tab(pending, pending.title(), null, _new_tab_index())
	_tabs.set_tab_tooltip(_tab_of(pending), String(Core.ssh_location(path).get("display", path)))
	_tabs.set_host(_tab_of(pending), PendingTab.host_of(path))
	return pending


## Opens the next pending tab once the frame being built now is drawn: at the
## next frame's start (headless Godot draws nothing, but frames go on).
func _open_pending_later() -> void:
	if _pending.is_empty() or _pending_queued:
		return
	_pending_queued = true
	get_tree().process_frame.connect(_open_next_pending, CONNECT_ONE_SHOT)


## Opens the shown pending tab, else the first; the next one follows once
## this one is ready (`READY_WAIT_SEC` at most), so the shown tab gets the
## machine first and the others never stall the window for long. A tab on an
## SSH host waits on the network, not the machine: the next one follows at once.
func _open_next_pending() -> void:
	_pending_queued = false
	_pending_started = true
	if _pending.is_empty():
		return
	var next: PendingTab = _node_at(_tabs.current_tab) as PendingTab
	if next == null:
		next = _pending[0]
	var page: RepoTab = _open_pending(next)
	if _pending.is_empty():
		return
	if page == null or page.session == null or page.is_ssh():
		_open_pending_later()
		return
	var done: Array[bool] = [false]
	var then: Callable = func() -> void:
		if not done[0]:
			done[0] = true
			_open_pending_later()
	var waits: Array[bool] = [false, not (page.visible and page.view == WorktreeView.View.HISTORY)]
	var arrived: Callable = func(which: int) -> void:
		waits[which] = true
		if waits[0] and waits[1]:
			then.call()
	page.session.status_changed.connect(arrived.bind(0), CONNECT_ONE_SHOT)
	page.session.graph_loaded.connect(func(_rows: int, _error: String) -> void: arrived.call(1), CONNECT_ONE_SHOT)
	get_tree().create_timer(READY_WAIT_SEC).timeout.connect(then)


## Opens `pending` in its tab's place (shown if it was).
func _open_pending(pending: PendingTab) -> RepoTab:
	if not _pending.has(pending):
		return null
	_pending.erase(pending)
	var index: int = _tab_of(pending)
	var page: RepoTab = null
	if index >= 0:
		var shown: bool = index == _tabs.current_tab
		page = open_repo(pending.path, not shown, index)
		if shown:
			_trace_tab(page)
	index = _tab_of(pending)
	if index >= 0:
		_remove_tab(index)
	pending.queue_free()
	_current = _tabs.current_tab if _tabs.tab_count > 0 else -1
	_update_view()
	_update_tab_icons()
	_save_tabs()
	if _pending.is_empty():
		StartupTrace.mark("tabs_loaded")
	return page


func _save_tabs() -> void:
	if _restoring:
		return
	var tabs: Array[Dictionary] = []
	var active: int = -1
	for i: int in _tabs.tab_count:
		var node: Control = _node_at(i)
		var page: RepoTab = node as RepoTab
		var kind: TabPage = _kind_of(node) if page == null else null
		if node is PendingTab:
			tabs.append({"path": (node as PendingTab).path})
		elif page != null and (not page.has_error() or page.awaits_host()) and not page.repo_path().is_empty():
			tabs.append({"path": page.repo_path()})
		elif kind != null:
			tabs.append({"page": String(kind.kind)})
		else:
			continue
		if i == _tabs.current_tab:
			active = tabs.size() - 1
	var error: String = Core.save_tabs(tabs, active)
	if not error.is_empty():
		_toasts.show_toast("Cannot save settings", L10n.config_error(error))


func _update_view() -> void:
	var shown: Control = _node_at(_tabs.current_tab)
	_tab_strip.visible = _tabs.tab_count > 0
	for page: RepoTab in _pages:
		page.visible = page == shown
	for pending: PendingTab in _pending:
		pending.visible = pending == shown
	for kind: TabPage in _kinds.values():
		kind.node.visible = kind.node == shown or (kind.fills_window and _tabs.tab_count == 0)
	var page: RepoTab = shown as RepoTab
	var kind: TabPage = _kind_of(shown) if page == null else null
	var context: String = page.title() if page != null else tr(kind.title if kind != null else "Home")
	if shown is PendingTab:
		context = (shown as PendingTab).title()
	# The window is shared: a Main freed after the next one started (smoke
	# tests; a deferred language change still reaches it) must not retitle it.
	if not is_queued_for_deletion():
		get_window().title = "%s - gitbello %s" % [context, Core.core_version()]
	_queue_fit_tabs()


## Tells the core which worktree is on screen and whether the window has focus:
## the shown worktree's jobs start first (ARCHITECTURE §3.4), and worktrees it
## polls (network folders, SSH hosts, folders it cannot watch) refresh often
## only while shown in a window that is focused, or at least not minimized (§3.6).
func _sync_foreground() -> void:
	var active: RepoTab = current_page()
	var window: Window = get_window()
	Core.set_foreground(
		active.session if active != null else null,
		window.has_focus(),
		window.mode == Window.MODE_MINIMIZED,
	)


func _queue_fit_tabs() -> void:
	if not _fit_queued:
		_fit_queued = true
		_fit_tabs.call_deferred()


## Keeps + right after the last tab: the tab bar gets the tabs' own width and
## the spacer the rest, until the tabs overflow and the bar scrolls them.
func _fit_tabs() -> void:
	_fit_queued = false
	# A clipping bar reports no width of its own; ask for it unclipped.
	_tabs.clip_tabs = false
	var natural: float = _tabs.get_minimum_size().x + 1.0
	_tabs.clip_tabs = true
	var room: float = _tab_row.size.x - _add_button.get_combined_minimum_size().x \
			- 2.0 * float(_tab_row.get_theme_constant(&"separation"))
	var fits: bool = natural <= room
	_tab_spacer.visible = fits
	_tabs.size_flags_stretch_ratio = natural
	_tab_spacer.size_flags_stretch_ratio = maxf(room - natural, 1.0)


## Quits, after one question about the unsaved edits of every tab.
func request_quit() -> void:
	var current: RepoTab = current_page()
	var pages: Array[RepoTab] = _pages.duplicate()
	if current != null:
		pages.erase(current)
		pages.push_front(current)
	var asked: int = _open_requests.request_count()
	_leave_pages(pages, func() -> void:
		# A launch asked this window to open something while the question was
		# open, and ended: it stays for it.
		if _open_requests.request_count() == asked:
			_quit())


func _quit() -> void:
	save_open_views()
	if _window_memory != null:
		_window_memory.save()
	StartupTrace.mark("close_saved")
	# Everything is saved: the rest (stopping jobs, freeing the scene) runs
	# out of sight.
	Core.hide_windows()
	StartupTrace.mark("hidden")
	get_tree().quit()


## Saves every worktree's views for the next launch (the app quits).
func save_open_views() -> void:
	for page: RepoTab in _pages:
		page.save_views()


func _on_tab_changed(index: int) -> void:
	# Leaving a tab with an inline reword not saved asks first; the tab bar
	# goes back meanwhile.
	var leaving: RepoTab = _node_at(_current) as RepoTab
	if not _quiet_tabs and leaving != null and index != _current and leaving.active_view() != null \
			and leaving.active_view().reword_dirty():
		var target: Node = _tabs.get_tab_metadata(index) as Node
		_quiet_tabs = true
		_tabs.current_tab = _current
		_quiet_tabs = false
		leaving.active_view().leave_reword(func() -> void:
			for i: int in _tabs.tab_count:
				if _tabs.get_tab_metadata(i) == target:
					_tabs.current_tab = i)
		return
	_current = index
	_update_view()
	_save_tabs()
	var pending: PendingTab = _node_at(index) as PendingTab
	if pending != null and _pending_started:
		# Chosen before its turn: it opens next, now.
		_open_pending.call_deferred(pending)
	var active: RepoTab = current_page()
	if active != null:
		active.show_shared_view()
	_sync_foreground()
	var kind: TabPage = _kind_of(_node_at(index))
	if kind != null and kind.shown.is_valid():
		kind.shown.call()


## TabBar reordered its tabs (any tab, the app's own pages included).
func _on_tab_rearranged(_to: int) -> void:
	_sync_pages()
	_current = _tabs.current_tab
	_update_view()
	_save_tabs()


func _on_page_state(page: RepoTab) -> void:
	var index: int = _tab_of(page)
	if index < 0:
		return
	if _merge_duplicates(page):
		return
	_tabs.set_tab_title(index, page.title())
	_tabs.set_tab_tooltip(index, page.summary())
	if _tabs.host_at(index) != page.host_name():
		_tabs.set_host(index, page.host_name())
	_update_tab_icons()
	if index == _tabs.current_tab:
		_update_view()
		_save_tabs()
		# The shown worktree may have changed.
		_sync_foreground()


## Two tabs of one repository (known once its worktrees are read) become one:
## the later tab's worktrees move into the earlier one. Returns whether
## `page` was merged away.
func _merge_duplicates(page: RepoTab) -> bool:
	if page.main_worktree().is_empty():
		return false
	for other: RepoTab in _pages:
		if other == page or other.main_worktree().is_empty() or not Paths.same(other.key(), page.key()):
			continue
		var keep: RepoTab = other if _pages.find(other) < _pages.find(page) else page
		var drop: RepoTab = page if keep == other else other
		var was_current: bool = current_page() == drop
		var shown: String = drop.active_view().worktree_path() if drop.active_view() != null else ""
		for v: WorktreeView in drop.release_views():
			keep.adopt(v)
		var index: int = _tab_of(drop)
		drop.queue_free()
		_remove_tab(index)
		if was_current:
			_tabs.current_tab = _tab_of(keep)
			if not shown.is_empty():
				keep.show_worktree(shown)
		_update_view()
		_save_tabs()
		return drop == page
	return false


## Each repo tab's leading icon is its status marker, or the spinner while
## its repository runs a job (UX.md Repo tabs). The app's own pages show
## their icon.
func _update_tab_icons() -> void:
	var spinning: bool = false
	for page: RepoTab in _pages:
		var i: int = _tab_of(page)
		var sessions: Array[RepoSession] = []
		for v: WorktreeView in page.views():
			sessions.append(v.session)
		var busy: bool = _feedback.any_busy(sessions)
		spinning = spinning or busy
		_tabs.set_marker(i, page.marker())
		_tabs.set_spinner(i, AppTheme.spinner(_spin_frame, ThemeManager.light) if busy else null)
	for pending: PendingTab in _pending:
		spinning = true
		_tabs.set_spinner(_tab_of(pending), AppTheme.spinner(_spin_frame, ThemeManager.light))
	if spinning and _spinner.is_stopped():
		_spinner.start()
	elif not spinning and not _spinner.is_stopped():
		_spinner.stop()
	_queue_fit_tabs()


## Tab `index`'s tooltip card: a repository's worktrees, null for a page.
func _tab_card(index: int) -> Control:
	var page: RepoTab = _tabs.get_tab_metadata(index) as RepoTab
	if page == null:
		return null
	var path: String = page.main_worktree()
	var mode: String = page.session.watch_mode() if page.session != null else "watched"
	if path.is_empty():
		path = page.repo_path()
	# On an SSH host, user@host:/path as Home shows it.
	path = String(Core.ssh_location(path).get("display", path))
	return RepoTabCard.build(page.title(), path, page.worktrees(), mode)


## The app's own pages' tab titles and icons, after a language or theme change.
func _update_page_tabs() -> void:
	for page: TabPage in _kinds.values():
		var i: int = _tab_of(page.node)
		if i >= 0:
			_tabs.set_tab_title(i, tr(page.title))
			_tabs.set_tab_icon(i, AppTheme.icon(page.icon))
	_queue_fit_tabs()


## A dropped repository folder opens; a folder outside any repository offers
## Initialize or Scan (see `LibraryOps.add_folder`). Dropped patches (files
## that read as a diff or mailbox, whatever their name) go to Apply patch on
## the open repository.
func _on_files_dropped(files: PackedStringArray) -> void:
	var patches: PackedStringArray = PackedStringArray()
	for file: String in files:
		if FileAccess.file_exists(file) and Core.is_patch_file(file):
			patches.append(file)
		else:
			_library.add_folder(file if DirAccess.dir_exists_absolute(file) else file.get_base_dir())
	if patches.is_empty():
		return
	var page: RepoTab = current_page()
	if page == null or page.session == null or not page.session.is_ready():
		_toasts.show_toast("Cannot apply a patch", tr("Open a repository first"))
		return
	page.ops().apply_patch(patches)


func _apply_theme() -> void:
	_tabs.max_tab_width = get_theme_constant(&"max_tab_width", &"Shell")
	_queue_fit_tabs()
	_toasts.offset_bottom = -float(get_theme_constant(&"bottom_margin", &"Toasts"))


# --- Actions ----------------------------------------------------------------

## A Home card's menu acts on the library entry it was opened on, so these are
## left out of the palette.
func _register_home_row_actions() -> void:
	var pinned: Callable = func() -> bool: return bool(_home.menu_row().get("pinned", false))
	for entry: Array in [[&"home.row_open", "Open", Home.RowItem.OPEN],
			[&"home.row_pin", "Pin", Home.RowItem.PIN], [&"home.row_unpin", "Unpin", Home.RowItem.PIN],
			[&"home.row_rename", "Rename…", Home.RowItem.RENAME],
			[&"home.row_relocate", "Change location…", Home.RowItem.RELOCATE],
			[&"home.row_show", "Show in file manager", Home.RowItem.SHOW],
			[&"home.row_terminal", "Open terminal", Home.RowItem.TERMINAL],
			[&"home.row_copy_path", "Copy path", Home.RowItem.COPY],
			[&"home.row_remove", "Remove from list", Home.RowItem.REMOVE],
			[&"home.row_forward_agent", "Forward my ssh agent", Home.RowItem.FORWARD_AGENT],
			[&"home.row_worktrees", "Worktrees…", Home.RowItem.WORKTREES]]:
		var item: Home.RowItem = entry[2]
		Actions.register(entry[0], entry[1], "Home", func() -> void: _home.run_menu_item(item)).hidden = true
	Actions.get_action(&"home.row_remove").list_key = "Delete"
	Actions.set_visible(&"home.row_pin", func() -> bool: return not pinned.call())
	Actions.set_visible(&"home.row_unpin", pinned)
	Actions.set_visible(&"home.row_worktrees", func() -> bool:
		var card: HomeCard = _home.row_for(String(_home.menu_row().get("path", "")))
		return card != null and card.worktrees_button() != null)
	# A repository on an SSH host (docs/SSH.md): no folder here, and ssh's
	# agent forwarding per host.
	var row_host: Callable = func() -> String:
		return String(Core.ssh_location(String(_home.menu_row().get("path", ""))).get("host", ""))
	var local_row: Callable = func() -> bool: return String(row_host.call()).is_empty()
	for id: StringName in [&"home.row_show", &"home.row_relocate"]:
		var action: ActionRegistry.Action = Actions.get_action(id)
		action.enabled = local_row
		action.reason = _says("On an SSH host")
	Actions.set_visible(&"home.row_forward_agent", func() -> bool: return not local_row.call())
	Actions.set_checked(&"home.row_forward_agent", func() -> bool:
		var host: String = String(row_host.call())
		return not host.is_empty() and Core.forward_agent(host))


## The tab actions beside Close tab: they act on the tab whose menu is open,
## else on the shown tab (`_tab_target`). Open in ▸ and Copy path are a tab
## menu's only, left out of the palette (Repository → Open in ▸ is there).
func _register_tab_actions() -> void:
	var target_index: Callable = func() -> int: return _tab_of(_tab_target())
	Actions.register(&"tab.close_others", "Close others", "Tabs",
			func() -> void:
				var kept: Control = _tab_target()
				var others: Array[Control] = _tab_nodes()
				others.erase(kept)
				close_tabs(others,
						func() -> void:
							if _tab_of(kept) >= 0:
								_tabs.current_tab = _tab_of(kept)),
			PackedStringArray(), func() -> bool: return _tabs.tab_count > 1, _says("No other tab"))
	Actions.register(&"tab.close_right", "Close tabs to the right", "Tabs",
			func() -> void:
				var right: Array[Control] = _tab_nodes()
				right.assign(right.slice(int(target_index.call()) + 1))
				close_tabs(right),
			PackedStringArray(),
			func() -> bool: return target_index.call() >= 0 and target_index.call() < _tabs.tab_count - 1,
			_says("No tab to the right"))
	Actions.register(&"tab.close_all", "Close all tabs", "Tabs",
			func() -> void: close_tabs(_tab_nodes()), PackedStringArray(),
			func() -> bool: return _tabs.tab_count > 0, _says("No tab open"))
	Actions.register(&"tab.reopen_closed", "Reopen closed tab", "Tabs", reopen_closed_tab,
			PackedStringArray(["Ctrl+Shift+T"]), func() -> bool: return _closed.has_closed(_is_closed),
			_says("No closed tab"))
	var folder: Callable = func() -> bool: return not _tab_folder().is_empty()
	Actions.register(&"tab.open_terminal", "Open terminal", "Tabs",
			func() -> void:
				var error: String = Core.open_terminal(_tab_folder())
				if not error.is_empty():
					_toasts.show_toast("Cannot open a terminal", L10n.launch_error(error))).hidden = true
	Actions.register(&"tab.show_in_file_manager", "Show in file manager", "Tabs",
			func() -> void:
				var error: Error = OS.shell_show_in_file_manager(_tab_folder())
				if error != OK:
					_toasts.show_toast("Cannot open the file manager", error_string(error))).hidden = true
	Actions.register(&"tab.copy_path", "Copy path", "Tabs",
			func() -> void: DisplayServer.clipboard_set(_tab_folder())).hidden = true
	for id: StringName in [&"tab.open_terminal", &"tab.show_in_file_manager", &"tab.copy_path"]:
		Actions.set_visible(id, folder)


## Every tab's node, in tab order.
func _tab_nodes() -> Array[Control]:
	var out: Array[Control] = []
	for i: int in _tabs.tab_count:
		out.append(_node_at(i))
	return out


## The Git log tab's actions (docs/GIT_LOG.md); those on its selected row
## show only while the tab does.
func _register_git_log_actions() -> void:
	Actions.register(&"view.git_log", "Git log", "View", func() -> void: open_page(&"git_log"),
			PackedStringArray(["Ctrl+Shift+L"]))
	Actions.register(&"git_log.clear", "Clear Git log…", "View", _confirm_clear_git_log)
	var shown: Callable = func() -> bool: return _shown_git_log() != null
	var run: Callable = func() -> Dictionary:
		var page: Variant = _shown_git_log()
		return page.selected() if page != null else {}
	var any: Callable = func() -> bool: return not (run.call() as Dictionary).is_empty()
	var none: Callable = _says("Select an action")
	Actions.register(&"git_log.stop", "Stop the action", "Git log", func() -> void: git_log().stop_selected(),
			PackedStringArray(), any, none)
	Actions.set_visible(&"git_log.stop", func() -> bool: return bool((run.call() as Dictionary).get("can_stop", false)))
	Actions.register(&"git_log.copy_commands", "Copy git commands", "Git log",
			func() -> void: git_log().copy_text("commands"), PackedStringArray(),
			func() -> bool: return not (run.call() as Dictionary).get("commands", []).is_empty(),
			func() -> String: return "No git commands" if any.call() else "Select an action")
	Actions.register(&"git_log.copy_output", "Copy commands and output", "Git log",
			func() -> void: git_log().copy_text("all"), PackedStringArray(), any, none)
	Actions.register(&"git_log.open_repository", "Open its repository", "Git log",
			func() -> void: git_log().open_repository(), PackedStringArray(), any, none)
	for id: StringName in [&"git_log.copy_commands", &"git_log.copy_output", &"git_log.open_repository"]:
		Actions.set_visible(id, shown)


func _register_actions() -> void:
	var has_repo: Callable = func() -> bool: return current_page() != null
	var can_close_tab: Callable = func() -> bool: return _tabs.tab_count > 0
	var many_tabs: Callable = func() -> bool: return _tabs.tab_count > 1
	var no_repo: Callable = func() -> String: return "No repository"
	Actions.register(&"app.command_palette", "Command palette", "App",
			_palette.open, PackedStringArray(["Ctrl+Shift+P", "Ctrl+K"]))
	Actions.register(&"app.keyboard_shortcuts", "Keyboard shortcuts…", "App",
			func() -> void: settings_window().open_shortcuts(), PackedStringArray(["Ctrl+Slash"]))
	Actions.register(&"app.quit", "Quit", "App",
			request_quit, PackedStringArray(["Ctrl+Q"]))
	Actions.register(&"app.about", "About gitbello", "App", _show_about)
	Actions.register(&"app.whats_new", "What's new", "App", func() -> void: OS.shell_open(PROJECT_URL + "/releases"))
	Actions.register(&"app.report_issue", "Report an issue", "App",
			func() -> void: OS.shell_open(PROJECT_URL + "/issues/new"))
	Actions.register(&"app.open_config_folder", "Open config folder", "App",
			func() -> void: OS.shell_open(Core.config_folder()), PackedStringArray(),
			func() -> bool: return not Core.config_folder().is_empty() and DirAccess.dir_exists_absolute(Core.config_folder()),
			_says("No config folder yet"))
	Actions.register(&"home.open", "Home", "App", open_home, PackedStringArray(["Ctrl+N"]))
	Actions.register(&"view.activity", "Activity", "View", func() -> void: open_page(&"activity"))
	_register_git_log_actions()
	_register_home_row_actions()
	Actions.register(&"repo.clone", "Clone repository…", "Repository", func() -> void: _library.clone())
	Actions.register(&"repo.add_existing", "Open repository…", "Repository", _library.add_existing,
			PackedStringArray(["Ctrl+O"]))
	Actions.register(&"repo.open_ssh", "Open on SSH host…", "Repository",
			func() -> void: _library.open_ssh())
	Actions.register(&"repo.scan", "Scan folder for repositories…", "Repository",
			func() -> void: _library.scan())
	Actions.register(&"repo.cleanup_library", "Clean up repositories…", "Repository", _library.clean_up)
	Actions.register(&"repo.create", "Create repository…", "Repository", _library.create)
	Actions.register(&"repo.init", "Initialize folder…", "Repository", func() -> void: _library.init_folder())
	var can_trust: Callable = func() -> bool: return current_view() != null and current_view().can_trust()
	Actions.register(&"repo.trust_folder", "Trust this folder", "Repository",
			func() -> void: current_view().trust_folder(), PackedStringArray(), can_trust,
			_says("git doesn't refuse this folder"))
	Actions.set_visible(&"repo.trust_folder", can_trust)
	Actions.register(&"repo.refresh", "Refresh", "Repository",
			func() -> void: current_page().session.refresh(), PackedStringArray(["F5"]), has_repo, no_repo)
	Actions.register(&"tab.close", "Close tab", "Tabs",
			func() -> void: close_tab(_tab_of(_tab_target())), PackedStringArray(["Ctrl+W"]), can_close_tab, no_repo)
	_register_tab_actions()
	Actions.register(&"tab.next", "Next tab", "Tabs",
			func() -> void: _tabs.current_tab = (_tabs.current_tab + 1) % _tabs.tab_count,
			PackedStringArray(["Ctrl+Tab"]), many_tabs, _says("Open another repository"))
	Actions.register(&"tab.previous", "Previous tab", "Tabs",
			func() -> void: _tabs.current_tab = (_tabs.current_tab - 1 + _tabs.tab_count) % _tabs.tab_count,
			PackedStringArray(["Ctrl+Shift+Tab"]), many_tabs, _says("Open another repository"))
	Actions.register(&"view.history", "History", "View",
			func() -> void: current_view().show_history(),
			PackedStringArray(), has_repo, no_repo)
	Actions.register(&"view.changes", "Changes", "View",
			func() -> void: current_page().show_view(WorktreeView.View.CHANGES),
			PackedStringArray(), has_repo, no_repo)
	# Through the places left by jumps and changes of view (`Steps`).
	Actions.register(&"nav.back", "Back", "View", func() -> void: _go_back(), PackedStringArray(["Alt+Left"]),
			func() -> bool: return _goes_back_in_definitions() or (current_page() != null and current_page().can_go(false)),
			func() -> String: return "Nowhere to go back to" if current_page() != null else "No repository")
	Actions.register(&"nav.forward", "Forward", "View",
			func() -> void: current_page().go(true), PackedStringArray(["Alt+Right"]),
			func() -> bool: return current_page() != null and current_page().can_go(true),
			func() -> String: return "Nowhere to go forward to" if current_page() != null else "No repository")
	# Next and previous go round the switch's shown buttons.
	Actions.register(&"view.next", "Next view", "View",
			func() -> void: current_view().cycle_view(1), PackedStringArray(["Alt+PageDown"]), has_repo, no_repo)
	Actions.register(&"view.previous", "Previous view", "View",
			func() -> void: current_view().cycle_view(-1), PackedStringArray(["Alt+PageUp"]), has_repo, no_repo)
	Actions.register(&"view.shelves", "Shelves", "View",
			func() -> void: current_page().show_view(WorktreeView.View.SHELVES), PackedStringArray(), has_repo, no_repo)
	# The switch's ⋯: open, order and pin the views.
	Actions.register(&"view.manage", "Manage views…", "View",
			func() -> void: current_view().open_views_popover(), PackedStringArray(), has_repo, no_repo)
	var pin_action: ActionRegistry.Action = Actions.register(&"view.toggle_pin", "Pin view", "View",
			func() -> void: current_view().toggle_pin(), PackedStringArray(),
			func() -> bool:
				return current_view() != null and not (WorktreeView.is_pinned(current_view().view)
						and WorktreeView.pinned_views().size() < 2),
			func() -> String: return "No repository" if current_view() == null else "The last pinned view")
	pin_action.dynamic_label = func() -> String:
		return "Unpin view" if current_view() != null and WorktreeView.is_pinned(current_view().view) else ""
	Actions.register(&"view.close", "Close view", "View",
			func() -> void: current_view().close_view(current_view().view), PackedStringArray(),
			func() -> bool: return current_view() != null and current_view().can_close_view(),
			func() -> String: return "No repository" if current_view() == null else "Pinned view")
	# Alt+number follows the switch as it shows: Shelves, Compare and File
	# history come and go, so the third button is not always the same view.
	for i: int in VIEW_SHORTCUTS:
		var index: int = i
		var numbered: ActionRegistry.Action = Actions.register(StringName("view.select_%d" % (i + 1)),
				"Show view %d" % (i + 1), "View",
				func() -> void: Actions.run_action(current_view().view_action_at(index)),
				PackedStringArray(["Alt+%d" % (i + 1)]),
				func() -> bool:
					return current_view() != null and Actions.is_enabled(current_view().view_action_at(index)),
				func() -> String:
					if current_view() == null:
						return "No repository"
					var id: StringName = current_view().view_action_at(index)
					return Actions.disabled_reason(id) if id != &"" else "No such view")
		numbered.hidden = true
	for i: int in CHIP_SHORTCUTS:
		var index: int = i
		var action: ActionRegistry.Action = Actions.register(StringName("worktree.select_%d" % (i + 1)),
				"Show worktree %d" % (i + 1), "Worktrees",
				func() -> void: current_page().select_chip(index), PackedStringArray(["Ctrl+%d" % (i + 1)]),
				func() -> bool: return current_page() != null and not current_page().strip().path_at(index).is_empty(),
				func() -> String: return "No repository" if current_page() == null else "No such worktree")
		action.hidden = true
	Actions.register(&"worktree.list", "Worktree list…", "Worktrees",
			func() -> void: current_page().strip().open_list(), PackedStringArray(["Ctrl+Shift+W"]),
			func() -> bool: return current_page() != null and current_page().strip().visible,
			func() -> String: return "No repository" if current_page() == null else "No other worktrees")
	Actions.register(&"worktree.previous", "Previous worktree", "Worktrees",
			func() -> void: current_page().show_previous_worktree(), PackedStringArray(["Ctrl+QuoteLeft"]),
			func() -> bool: return current_page() != null and not current_page().previous_worktree().is_empty(),
			func() -> String: return "No repository" if current_page() == null else "No previous worktree")
	_register_change_actions()
	_register_sync_actions()
	_register_branch_actions()
	_register_remote_actions()
	StackActions.register(self)
	CommitGroupActions.register(self)
	_register_merge_actions()
	_register_worktree_actions()
	_register_compare_actions()
	_register_file_history_actions()
	_register_search_actions()
	_register_files_actions()
	_register_tree_actions()
	# The views' own actions show the number of their place in the switch.
	for id: StringName in [&"view.changes", &"view.history", &"view.shelves", &"view.compare", &"view.file_history",
			&"view.search", &"view.files"]:
		var view_id: StringName = id
		Actions.get_action(id).shortcut_from = func() -> StringName:
			var place: int = current_view().view_position(view_id) if current_view() != null else -1
			return StringName("view.select_%d" % (place + 1)) if place >= 0 and place < VIEW_SHORTCUTS else &""
	Actions.register(&"app.settings", "Settings…", "App", _open_settings, PackedStringArray(["Ctrl+Comma"]))
	Actions.register(&"diff.cycle_mode", "Next diff mode", "View",
			func() -> void: _mode_diff_panel().cycle_mode(), PackedStringArray(["Ctrl+Shift+D"]),
			func() -> bool: return _mode_diff_panel() != null, _says("Select a file with diff modes"))
	var no_image: Callable = _says("Select an image")
	# Zoom acts on the diff shown: an image zooms, code changes size.
	var no_zoom: Callable = _says("Select a file")
	Actions.register(&"view.zoom_in", "Zoom in", "View", func() -> void: _zoom(1),
			PackedStringArray(["Ctrl+Equal", "Ctrl+Plus", "Ctrl+Kp Add"]), _can_zoom, no_zoom)
	Actions.register(&"view.zoom_out", "Zoom out", "View", func() -> void: _zoom(-1),
			PackedStringArray(["Ctrl+Minus", "Ctrl+Kp Subtract"]), _can_zoom, no_zoom)
	Actions.register(&"view.zoom_reset", "Reset zoom", "View", func() -> void: _zoom(0),
			PackedStringArray(["Ctrl+0", "Ctrl+Kp 0"]), _can_zoom, no_zoom)
	Actions.register(&"image.zoom_fit", "Fit to the view", "View",
			func() -> void: _zoomable_images().fit(), PackedStringArray(),
			func() -> bool: return _zoomable_images() != null, no_image)
	Actions.register(&"diff.open_file", "Open", "View",
			func() -> void:
				var page: RepoTab = current_page()
				page.ops().open_version_with(_diff_slot(page), {}),
			PackedStringArray(), func() -> bool: return not _open_path().is_empty(),
			_says("Select a file"))
	# Open in ▸'s Other app… (OpenWith): the file the current view's Open opens.
	Actions.register(OpenWith.OTHER_APP, "Open with other app…", "View",
			func() -> void: OpenWith.launch(_open_action(), {"other": true}), PackedStringArray(),
			func() -> bool: return Actions.is_enabled(_open_action()),
			func() -> String: return Actions.get_action(_open_action()).disabled_reason())
	Actions.register(&"diff.copy", "Copy", "Edit",
			func() -> void: _focused_diff().copy_selection(), PackedStringArray(["Ctrl+C"]),
			func() -> bool: return _focused_diff() != null and _focused_diff().can_copy())
	Actions.register(&"diff.select_all", "Select all", "Edit",
			func() -> void: _focused_diff().select_all(), PackedStringArray(["Ctrl+A"]),
			func() -> bool: return _focused_diff() != null and _focused_diff().row_count() > 0)
	Actions.register(&"diff.toggle_comment", "Toggle comment", "Edit",
			func() -> void: _focused_diff().editor.toggle_comment(), PackedStringArray(["Ctrl+K", "Ctrl+Slash"]),
			func() -> bool: return _focused_diff() != null and _focused_diff().is_editing(),
			_says("Click a line of the file to edit it"))
	Actions.register(&"diff.toggle_whole_file", "Show whole file", "View",
			func() -> void: _shown_diff_panel().toggle_whole_file(), PackedStringArray(),
			func() -> bool: return _shown_diff_panel() != null)
	Actions.register(&"diff.toggle_minimap", "Diff minimap", "View", _toggle_minimap)
	# Read-only diffs reload without (or with) their whitespace changes.
	Actions.register(&"diff.ignore_whitespace", "Show whitespace changes", "View",
			func() -> void: Core.set_diff_ignore_whitespace(not Core.diff_ignore_whitespace()))
	Actions.register(&"history.toggle_compact", "Compact history rows", "View", _toggle_history_compact)
	Actions.register(&"history.compact_rows", "Compact rows", "View", _set_history_compact.bind(true))
	Actions.register(&"history.detailed_rows", "Detailed rows", "View", _set_history_compact.bind(false))
	# Alt+Down in a filter field: its options (filters and view settings).
	Actions.register(&"view.options", "Filter and view options", "View",
			func() -> void: _focused_filter_field().open_options(), PackedStringArray(["Alt+Down"]),
			func() -> bool:
				var field: FilterField = _focused_filter_field()
				return field != null and field.options_popover() != null,
			_says("Focus a filter or search field"))
	# Alt+Up in a field that says which version it reads, and anywhere in
	# Files: its picker.
	Actions.register(&"view.version", "Choose version…", "View",
			func() -> void: _shown_version_button().open_picker(), PackedStringArray(["Alt+Up"]),
			func() -> bool: return _shown_version_button() != null, _says("Focus Search's field"))
	Actions.register(&"history.toggle_graph", "Show history graph", "View", _toggle_history_graph)
	var can_jump: Callable = func() -> bool:
		var stream: DiffStream = _all_files_stream()
		if stream != null:
			return stream.entry_count() > 0
		return _preview_panel() != null or _navigable_diff() != null
	var no_jump: Callable = func() -> String:
		var view: WorktreeView = current_view()
		if view != null and view.view == WorktreeView.View.FILES and _focused_diff() in [null, view.files_view().panel().view()]:
			return _unread_reason(view.files_view().changes_reason())
		return "Select a file with changes"
	Actions.register(&"diff.next_change", "Next change", "View",
			func() -> void: _jump_to_change(true), PackedStringArray(["F7"]), can_jump, no_jump)
	Actions.register(&"diff.previous_change", "Previous change", "View",
			func() -> void: _jump_to_change(false), PackedStringArray(["Shift+F7"]), can_jump, no_jump)
	var on_moved: Callable = func() -> bool: return _moved_diff() != null
	Actions.register(&"diff.go_to_moved", "Go to moved lines", "View",
			func() -> void:
				var diff: DiffView = _moved_diff()
				if diff != null:
					diff.jump_to_moved_from_selection(),
			PackedStringArray(["Ctrl+F7"]), on_moved, _says("Put the caret on moved lines"))
	Actions.set_visible(&"diff.go_to_moved", on_moved)
	Actions.register(&"diff.retry", "Retry diff", "View",
			func() -> void:
				var page: RepoTab = current_page()
				if page.view == WorktreeView.View.HISTORY:
					page.history().details().retry_diff()
				elif page.view == WorktreeView.View.COMPARE:
					page.active_view().compare().retry()
				elif page.view == WorktreeView.View.FILES:
					page.active_view().files_view().retry()
				else:
					page.changes().retry_diff(),
			PackedStringArray(), func() -> bool:
				var page: RepoTab = current_page()
				if page == null or page.session == null or not page.session.is_ready() \
						or page.view == WorktreeView.View.FILE:
					return false
				var panel: DiffPanel = _view_diff_panel(page)
				return panel != null and panel.can_retry(), _says("No failed diff"))
	for choice: String in ["system", "light", "dark"]:
		Actions.register(StringName("view.theme_" + choice), "Theme: %s" % choice.capitalize(), "View",
				_set_theme.bind(choice))


## A disabled reason that is always `text`.
static func _says(text: String) -> Callable:
	return func() -> String: return text


## `why` when it is set, else `then`: the first of two disabled reasons.
static func _or(why: String, then: String) -> String:
	return why if not why.is_empty() else then


## Why nothing can run on the current repository (English, translated where
## shown), or "" when it is open and loaded.
func _repo_block() -> String:
	var page: RepoTab = current_page()
	if page == null:
		return "No repository"
	if page.session == null or not page.session.is_ready():
		return "Loading the repository"
	return ""


## `_repo_block`, else why the current repository is not showing `view`.
func _view_block(view: WorktreeView.View) -> String:
	var why: String = _repo_block()
	if not why.is_empty() or current_page().view == view:
		return why
	match view:
		WorktreeView.View.CHANGES:
			return "Switch to Changes"
		WorktreeView.View.HISTORY:
			return "Switch to History"
		WorktreeView.View.SHELVES:
			return "Switch to Shelves"
	return "Not in this view"


## The file list of the current view (Changes', a shelf's, the commit's
## files, Compare's or Files' tree), or null.
func _tree_list() -> FoldingFileList:
	var page: RepoTab = current_page()
	if page == null or page.session == null or not page.session.is_ready():
		return null
	return page.active_view().file_list()


## The folder the folder actions act on (`WorktreeView.target_folder`), from
## the top of the worktree, or "".
func _tree_folder() -> String:
	return current_view().target_folder().trim_suffix("/") if _tree_list() != null or FolderTarget.is_set() else ""


## The file the file menus' Copy path and Commit history take: the diff's, a
## match's, or the one under the cursor.
func _menu_path() -> String:
	var page: RepoTab = current_page()
	if page == null or page.session == null or not page.session.is_ready():
		return ""
	match page.view:
		WorktreeView.View.SEARCH:
			return page.active_view().search().target_path()
		WorktreeView.View.CHANGES:
			return String(page.active_view().file_history_target().get("path", ""))
	return _open_path()


## File lists as a tree (docs/UX.md): a folder row's own actions and the
## list's Collapse all folders / Expand all folders.
func _register_tree_actions() -> void:
	# Each list's Show: List / Tree, saved app-wide (no default shortcut).
	for toggle: Array in [[&"changes.tree", "Show changes as a tree", "Changes", "changes"],
			[&"history.files_tree", "Show commit files as a tree", "History", "commit"],
			[&"compare.tree", "Show compared files as a tree", "Compare", "compare"],
			[&"shelf.tree", "Show shelved files as a tree", "Shelves", "shelf"]]:
		var list: String = String(toggle[3])
		Actions.register(toggle[0] as StringName, String(toggle[1]), String(toggle[2]),
				func() -> void: Core.set_list_tree(list, not Core.list_tree(list)))
		Actions.set_checked(toggle[0] as StringName, func() -> bool: return Core.list_tree(list))
	Actions.set_dynamic_icon(&"view.changes", func() -> StringName:
		return &"FileTree" if Core.list_tree("changes") else &"FileList")
	var in_tree: Callable = func() -> bool:
		var list: FoldingFileList = _tree_list()
		return list != null and list.is_tree()
	var not_tree: Callable = func() -> String:
		return _or(_repo_block(), "Show the files as a tree")
	Actions.register(&"tree.collapse_folders", "Collapse all folders", "View",
			func() -> void: _tree_list().set_folders_open(false), PackedStringArray(), in_tree, not_tree)
	# Not in Files: it would read every ignored folder.
	Actions.register(&"tree.expand_folders", "Expand all folders", "View",
			func() -> void: _tree_list().set_folders_open(true), PackedStringArray(),
			func() -> bool: return in_tree.call() and not _tree_list() is FilesTreeList,
			func() -> String: return "Not in this view" if _tree_list() is FilesTreeList else String(not_tree.call()))
	var folder_dir: Callable = func() -> String:
		var folder: String = _tree_folder()
		return current_page().session.toplevel().path_join(folder) if not folder.is_empty() else ""
	var on_disk: Callable = func() -> bool:
		var dir: String = String(folder_dir.call())
		return not dir.is_empty() and not _shows_other_version() and DirAccess.dir_exists_absolute(dir)
	var not_on_disk: Callable = func() -> String:
		if _tree_folder().is_empty():
			return _or(_repo_block(), "Select a folder")
		return "Not the working copy" if _shows_other_version() else "The folder isn't in the working copy"
	Actions.register(&"tree.open_terminal", "Open terminal", "View",
			func() -> void: current_page().ops().open_terminal(String(folder_dir.call())), PackedStringArray(),
			on_disk, not_on_disk)
	Actions.register(&"tree.show_folder", "Show in file manager", "View",
			func() -> void: current_page().ops().show_in_file_manager(String(folder_dir.call())), PackedStringArray(),
			on_disk, not_on_disk)
	Actions.register(&"search.in_folder", "Search in the selected folder", "Search",
			func() -> void: SearchIn.request(_tree_folder() + "/"), PackedStringArray(),
			func() -> bool: return not _tree_folder().is_empty(),
			func() -> String: return _or(_repo_block(), "Select a folder"))
	# Search reads no shelf.
	Actions.set_visible(&"search.in_folder", func() -> bool:
		return current_view() == null or current_view().view != WorktreeView.View.SHELVES)


## Changes-panel actions; they run on the current worktree's changes view.
func _register_change_actions() -> void:
	var repo_ready: Callable = func() -> bool:
		var page: RepoTab = current_page()
		return page != null and page.session != null and page.session.is_ready()
	var in_changes: Callable = func() -> bool:
		var page: RepoTab = current_page()
		return page != null and page.session != null and page.session.is_ready() \
				and page.view == WorktreeView.View.CHANGES
	var changes: Callable = func() -> ChangesView: return current_page().changes()
	var has_file: Callable = func() -> bool:
		return in_changes.call() and not current_page().changes().current_path().is_empty()
	var no_file: Callable = _says("Select a changed file")
	Actions.register(&"changes.clear_filters", "Clear all filters", "Changes",
			func() -> void: changes.call().filter_field().clear_filters(), PackedStringArray(),
			func() -> bool: return in_changes.call() and changes.call().filter_field().is_active(),
			func() -> String: return _or(_view_block(WorktreeView.View.CHANGES), "No filters on"))
	Actions.register(&"changes.clear_filter_options", "Clear filter options", "Changes",
			func() -> void: changes.call().filter_field().clear_options(), PackedStringArray(),
			func() -> bool: return in_changes.call() and not changes.call().filter_field().changed_options().is_empty(),
			func() -> String: return _or(_view_block(WorktreeView.View.CHANGES), "No filter options on"))
	var not_in_changes: Callable = func() -> String: return _view_block(WorktreeView.View.CHANGES)
	var not_ready: Callable = _repo_block
	Actions.register(&"changes.include_all", "Include all", "Changes",
			func() -> void: changes.call().pick_all(true), PackedStringArray(["Ctrl+Alt+S"]), repo_ready, not_ready)
	Actions.register(&"changes.exclude_all", "Leave out all", "Changes",
			func() -> void: changes.call().pick_all(false), PackedStringArray(["Ctrl+Shift+U"]), repo_ready, not_ready)
	# Find in file: Ctrl+F in a diff or a blame opens its find bar (below);
	# F3 and Shift+F3 step while one is open, before History's and Search's.
	Actions.register(&"diff.find", "Find in file", "Edit", func() -> void: _shown_find().open(),
			PackedStringArray(), func() -> bool: return _shown_find() != null, _says("Select a file"))
	# Ctrl+H: the find bar with its replace row, where the file shown can be
	# typed in (Changes' One file, Files).
	Actions.register(&"diff.replace", "Replace in file", "Edit", func() -> void: _replace_find().open_replace(),
			PackedStringArray(["Ctrl+H"]), func() -> bool: return _replace_find() != null,
			_says("Only in a file you can type in")).in_text_fields = true
	var replacing: Callable = func() -> bool:
		return _open_find() != null and _open_find().is_replacing()
	var replace_all: ActionRegistry.Action = Actions.register(&"diff.replace_all", "Replace all in file", "Edit",
			func() -> void: _open_find().replace_all(), PackedStringArray(["Ctrl+Alt+Enter"]),
			func() -> bool: return bool(replacing.call()) and _open_find().match_count() > 0, _says("No matches"))
	replace_all.visible = replacing
	replace_all.in_text_fields = true
	var finding: Callable = func() -> bool:
		return _open_find() != null and _open_find().match_count() > 0
	var find_open: Callable = func() -> bool: return _open_find() != null
	for entry: Array in [[&"diff.find_next", "Next match in file", true, "F3"],
			[&"diff.find_previous", "Previous match in file", false, "Shift+F3"]]:
		var forward: bool = entry[2]
		var step: ActionRegistry.Action = Actions.register(entry[0], entry[1], "Edit",
				func() -> void: _open_find().step(forward), PackedStringArray([entry[3]]), finding,
				_says("No matches"))
		step.in_text_fields = true
		step.visible = find_open
	# Ctrl+F: the find bar of the focused diff or blame, else the changed
	# files' filter, or the history search in History.
	Actions.register(&"view.find", "Find (filter changes, search history)", "View",
			func() -> void:
				var target: DiffFind = _focused_find()
				if target != null and target.can_open():
					target.open()
					return
				if _shown_git_log() != null:
					git_log().filter_field().focus_text()
					return
				var page: RepoTab = current_page()
				if page.view == WorktreeView.View.HISTORY:
					page.history().focus_search()
				elif page.view == WorktreeView.View.FILE:
					current_view().file_view().focus_filter()
				elif page.view == WorktreeView.View.COMPARE:
					current_view().compare().filter_field().focus_text()
				elif page.view == WorktreeView.View.SEARCH:
					current_view().search().focus_field()
				elif page.view == WorktreeView.View.FILES:
					current_view().files_view().focus_filter()
				else:
					changes.call().focus_filter(),
			PackedStringArray(["Ctrl+F"]),
			func() -> bool: return _shown_git_log() != null or repo_ready.call(), not_ready)
	var in_history: Callable = func() -> bool:
		var page: RepoTab = current_page()
		return page != null and page.session != null and page.view == WorktreeView.View.HISTORY \
				and page.history().has_matches()
	var no_matches: Callable = _says("No search")
	var next: ActionRegistry.Action = Actions.register(&"history.next_match", "Next search match", "History",
			func() -> void: current_page().history().step_match(true), PackedStringArray(["F3"]), in_history,
			no_matches)
	next.in_text_fields = true
	var previous: ActionRegistry.Action = Actions.register(&"history.previous_match", "Previous search match",
			"History", func() -> void: current_page().history().step_match(false), PackedStringArray(["Shift+F3"]),
			in_history, no_matches)
	previous.in_text_fields = true
	var not_searching: Callable = func() -> bool:
		return current_page() == null or current_page().view != WorktreeView.View.SEARCH
	next.visible = not_searching
	previous.visible = not_searching
	var parent: ActionRegistry.Action = Actions.register(&"history.go_to_parent", "Go to parent commit", "History",
			func() -> void: current_page().history().go_to_parent(), PackedStringArray(),
			func() -> bool:
				var page: RepoTab = current_page()
				return page != null and page.view == WorktreeView.View.HISTORY \
						and page.history().can_go_to_parent(),
			func() -> String: return _or(_view_block(WorktreeView.View.HISTORY), "No parent commit"))
	parent.hidden = true
	var history_ready: Callable = func() -> bool:
		var page: RepoTab = current_page()
		return page != null and page.view == WorktreeView.View.HISTORY and page.session.is_ready()
	var not_in_history: Callable = func() -> String: return _view_block(WorktreeView.View.HISTORY)
	Actions.register(&"history.current_branch", "Current branch only", "History",
			func() -> void: current_page().history().set_all_branches(false), PackedStringArray(), history_ready,
			not_in_history)
	Actions.register(&"history.all_branches", "Every branch", "History",
			func() -> void: current_page().history().set_all_branches(true), PackedStringArray(), history_ready,
			not_in_history)
	Actions.register(&"history.show_all", "Show all commits", "History", _set_history_only_matches.bind(false))
	Actions.register(&"history.show_matches", "Show only matching commits", "History",
			_set_history_only_matches.bind(true))
	# All files mode: every file of the commit in one scroll of cards.
	Actions.register(&"history.all_files", "Show all files of the commit", "History",
			func() -> void: _set_history_all_files(not Core.history_all_files()))
	var streaming: Callable = func() -> bool:
		return bool(history_ready.call()) and current_page().history().details().all_files()
	var not_streaming: Callable = func() -> String:
		return _or(_view_block(WorktreeView.View.HISTORY), "Turn on All files")
	Actions.register(&"history.collapse_all", "Collapse all files", "History",
			func() -> void: current_page().session.stream_collapse_all("commit"), PackedStringArray(), streaming,
			not_streaming)
	Actions.register(&"history.expand_all", "Expand all files", "History",
			func() -> void: current_page().session.stream_expand_all("commit"), PackedStringArray(), streaming,
			not_streaming)
	var view_ready: Callable = func() -> bool:
		return current_view() != null and current_view().session != null and current_view().session.is_ready()
	Actions.register(&"history.folder_history", "History of…", "History",
			func() -> void: current_view().ask_folder_history(), PackedStringArray(), view_ready,
			_says("Open a repository"))
	Actions.register(&"history.of_path", "Commit history of the selected path", "History",
			func() -> void:
				FolderHistory.request(_tree_folder() + "/" if not _tree_folder().is_empty() else _menu_path()),
			PackedStringArray(),
			func() -> bool: return not _tree_folder().is_empty() or not _menu_path().is_empty(),
			_says("Select a file"))
	Actions.register(&"history.add_filter", "Add search filter…", "History",
			func() -> void: current_view().ask_history_filter(), PackedStringArray(), view_ready,
			_says("Open a repository"))
	FolderHistory.opener = func(path: String) -> void:
		if view_ready.call():
			current_view().show_folder_history(path)
	FolderHistory.file_source = func() -> String:
		return String(current_view().file_history_target().get("path", "")) if view_ready.call() else ""
	FolderHistory.lines_source = func() -> Dictionary:
		return current_view().line_history_target() if view_ready.call() else {}
	SearchIn.opener = func(paths: PackedStringArray, scope: Variant) -> void:
		if view_ready.call():
			current_view().open_search("", scope, paths)
	SearchIn.file_source = func() -> String:
		return current_view().search_in_file() if view_ready.call() else ""
	SearchIn.scope_source = func() -> Variant:
		return current_view().search_in_scope() if view_ready.call() else null
	SearchIn.leaver = func(path: String) -> void:
		if view_ready.call():
			current_view().search().leave_out(path)
	OpenWith.target = func() -> String:
		var path: String = String(FolderHistory.file_source.call())
		# A new or ignored file has no history, but it opens.
		if path.is_empty() and view_ready.call() and current_view().view == WorktreeView.View.FILES:
			path = current_view().files_view().current_path()
		return current_view().session.toplevel().path_join(path) if not path.is_empty() else ""
	OpenWith.launcher = _open_with
	OpenWith.host_opener = func(url: String, how: Dictionary) -> void:
		var page: RepoTab = current_page()
		if page != null:
			page.ops().open_host_file(url, how)
	ActionRegistry.set_gate(_ssh_gate)
	var current_commit: ActionRegistry.Action = Actions.register(&"history.go_to_current_commit", "Go to current commit", "History",
			func() -> void: current_page().history().go_to_current_commit(), PackedStringArray(["F"]),
			func() -> bool:
				var focus: Control = get_viewport().gui_get_focus_owner()
				return bool(history_ready.call()) and not (focus is LineEdit or focus is TextEdit) \
						and current_page().history().can_go_to_current_commit(),
			func() -> String:
				var focus: Control = get_viewport().gui_get_focus_owner()
				var why: String = _view_block(WorktreeView.View.HISTORY)
				if why.is_empty() and (focus is LineEdit or focus is TextEdit):
					return "Leave the text field"
				return _or(why, "No commits yet"))
	current_commit.hidden = true
	# The Shelves band (its chips) reveals its selection like a list.
	var reveal_selection: ActionRegistry.Action = Actions.register(&"list.reveal_selection", "Scroll to selected row",
			"View", func() -> void:
				var focus: Control = get_viewport().gui_get_focus_owner()
				if focus is ShelfBand:
					(focus as ShelfBand).reveal_selection()
				else:
					VirtualList.reveal_in(VirtualList.revealable(focus)),
			PackedStringArray(["K"]),
			func() -> bool:
				var focus: Control = get_viewport().gui_get_focus_owner()
				if focus is ShelfBand:
					return (focus as ShelfBand).has_selection()
				return VirtualList.revealable(focus) != null,
			_says("Focus a list with a selection"))
	reveal_selection.hidden = true
	Actions.register(&"changes.show_file", "Show in file manager", "Changes",
			func() -> void: changes.call().show_file(), PackedStringArray(),
			func() -> bool: return has_file.call() and changes.call().is_file_on_disk(),
			func() -> String: return NOT_ON_DISK if has_file.call() else no_file.call())
	Actions.register(&"changes.focus_message", "Write commit message", "Changes",
			func() -> void:
				current_page().show_view(WorktreeView.View.CHANGES)
				changes.call().focus_message(),
			PackedStringArray(["Ctrl+Shift+M"]), repo_ready, not_ready)
	# Shelve… and Discard… act on the file from its menu or a shortcut, else on
	# the checked files (ChangesView.discard, ChangesView.shelve).
	Actions.register(&"changes.discard", "Discard…", "Changes",
			func() -> void: changes.call().discard(), PackedStringArray(["Delete"]),
			func() -> bool: return in_changes.call() and changes.call().can_discard(),
			func() -> String: return _or(_view_block(WorktreeView.View.CHANGES), "No changed files"))
	Actions.get_action(&"changes.discard").dynamic_label = func() -> String:
		return changes.call().scope_label(true) if in_changes.call() else ""
	Actions.get_action(&"changes.discard").palette_dynamic = true
	Actions.register(&"changes.shelve_lines", "Shelve lines…", "Changes",
			func() -> void: changes.call().shelve_lines(), PackedStringArray(),
			func() -> bool: return in_changes.call() and current_page().changes().can_shelve_lines(),
			func() -> String:
				var why: String = not_in_changes.call()
				return why if not why.is_empty() else "Select changed lines of a file the last commit has")
	Actions.register(&"changes.restore_line_endings", "Restore line endings", "Changes",
			func() -> void: changes.call().restore_line_endings(), PackedStringArray(),
			func() -> bool: return in_changes.call() and current_page().changes().can_restore_line_endings(),
			_says("No line endings to restore"))
	Actions.set_visible(&"changes.restore_line_endings", func() -> bool:
		return in_changes.call() and current_page().changes().can_restore_line_endings())
	Actions.register(&"changes.restore_bom", "Restore BOM", "Changes",
			func() -> void: changes.call().restore_bom(), PackedStringArray(),
			func() -> bool: return in_changes.call() and current_page().changes().can_restore_bom(),
			_says("No byte order mark to restore"))
	Actions.set_visible(&"changes.restore_bom", func() -> bool:
		return in_changes.call() and current_page().changes().can_restore_bom())
	Actions.register(&"changes.undo_discard", "Undo last discard", "Changes",
			func() -> void: changes.call().undo_discard(), PackedStringArray(),
			func() -> bool: return in_changes.call() and current_page().changes().can_undo_discard(),
			_says("No discard to undo"))
	# An applied patch's backup sits on the discard stack: its undo says so,
	# as Edit → Undo does.
	Actions.get_action(&"changes.undo_discard").dynamic_label = func() -> String:
		return "Undo apply patch" if in_changes.call() and current_page().changes().undo_discard_is_patch() else ""
	Actions.get_action(&"changes.undo_discard").palette_dynamic = true
	# Typing in a file (DIFF_VIEW.md): Ctrl+S saves the one shown, Ctrl+Shift+S
	# every one of the worktree; Edit → Undo takes a save back (the files as
	# before it; the edits stay, unsaved again).
	var save_file: ActionRegistry.Action = Actions.register(&"changes.save_file", "Save file", "File",
			func() -> void: current_view().unsaved().save(current_view().typed_path()), PackedStringArray(["Ctrl+S"]),
			func() -> bool: return repo_ready.call() and current_view().unsaved().is_unsaved(current_view().typed_path()),
			func() -> String: return _or(_repo_block(), "No unsaved edits"))
	save_file.in_text_fields = true
	var save_all: ActionRegistry.Action = Actions.register(&"changes.save_all", "Save all", "File",
			func() -> void: current_view().unsaved().save_all(), PackedStringArray(["Ctrl+Shift+S"]),
			func() -> bool: return repo_ready.call() and current_view().unsaved().has_any(),
			func() -> String: return _or(_repo_block(), "No unsaved edits"))
	save_all.in_text_fields = true
	Actions.register(&"changes.undo_save", "Undo save", "Changes",
			func() -> void: changes.call().undo_save(), PackedStringArray(),
			func() -> bool: return repo_ready.call() and current_page().session.newest_undo() == "save",
			_says("No save to undo"))
	# Ignore rules: quick rules on the highlighted files, the dialog, undo.
	var no_ignore: Callable = _says("Select files without conflicts")
	for quick: Array in [["file", "Ignore selected files"], ["extension", "Ignore files with this extension"],
			["folder", "Ignore this folder"]]:
		var kind: String = quick[0]
		Actions.register(StringName("changes.ignore_" + kind), String(quick[1]), "Changes",
				func() -> void: changes.call().ignore_quick(kind), PackedStringArray(),
				func() -> bool: return in_changes.call() and current_page().changes().can_ignore_quick(kind),
				no_ignore)
	Actions.register(&"changes.ignore", "Ignore…", "Changes",
			func() -> void: changes.call().open_ignore(), PackedStringArray(),
			func() -> bool: return in_changes.call() and current_page().changes().can_ignore(), no_ignore)
	Actions.register(&"changes.stop_ignoring", "Stop ignoring", "Changes",
			func() -> void: changes.call().stop_ignoring(), PackedStringArray(),
			func() -> bool: return in_changes.call() and current_page().changes().can_stop_ignoring(),
			_says("Select an ignored file (Ignored files)"))
	Actions.register(&"changes.hide_edits", "Hide my edits", "Changes",
			func() -> void: changes.call().hide_edits(), PackedStringArray(),
			func() -> bool: return in_changes.call() and current_page().changes().can_hide_edits(),
			_says("Select modified files the last commit has"))
	Actions.register(&"changes.show_edits", "Show edits again", "Changes",
			func() -> void: changes.call().show_edits(), PackedStringArray(),
			func() -> bool: return in_changes.call() and current_page().changes().can_show_edits(),
			_says("Select a file whose edits are hidden (Ignored files)"))
	Actions.register(&"changes.ignore_hint", "Ignore the suggested folder", "Changes",
			func() -> void: changes.call().ignore_hint_folder(), PackedStringArray(),
			func() -> bool: return in_changes.call() and current_page().changes().has_ignore_hint(),
			_says("No folder to suggest"))
	Actions.register(&"changes.undo_ignore", "Undo last ignore rule", "Changes",
			func() -> void: changes.call().undo_ignore(), PackedStringArray(),
			func() -> bool: return in_changes.call() and current_page().changes().can_undo_ignore(),
			_says("No ignore rule to undo"))
	Actions.register(&"changes.cancel_amend", "Cancel", "Changes",
			func() -> void: changes.call().commit_box().cancel_amend(), PackedStringArray(),
			func() -> bool: return in_changes.call() and changes.call().commit_box().is_amend() \
					and not changes.call().commit_box().is_busy(),
			func() -> String:
				var why: String = _view_block(WorktreeView.View.CHANGES)
				if why.is_empty():
					why = "Not amending" if not changes.call().commit_box().is_amend() else "Wait for the commit"
				return why)
	# Shelves (UX.md Shelves): on the highlighted file, the selected shelf,
	# or the newest one left on this branch by a switch.
	Actions.register(&"changes.shelve", "Shelve…", "Shelves",
			func() -> void: changes.call().shelve(), PackedStringArray(),
			func() -> bool: return in_changes.call() and current_page().changes().can_shelve(),
			_says("No changed files"))
	Actions.get_action(&"changes.shelve").dynamic_label = func() -> String:
		return current_page().changes().scope_label(false) if in_changes.call() else ""
	Actions.get_action(&"changes.shelve").palette_dynamic = true
	# All files mode: every changed file in one scroll of cards.
	Actions.register(&"changes.all_files", "Show all changed files", "Changes",
			func() -> void: _set_changes_all_files(not Core.changes_all_files()))
	var changes_streaming: Callable = func() -> bool:
		return in_changes.call() and current_page().changes().shows_changes_stream()
	var changes_not_streaming: Callable = func() -> String:
		return _or(_view_block(WorktreeView.View.CHANGES), "Turn on All files")
	Actions.register(&"changes.collapse_all", "Collapse all files", "Changes",
			func() -> void: current_page().session.stream_collapse_all("changes"), PackedStringArray(),
			changes_streaming, changes_not_streaming)
	Actions.register(&"changes.expand_all", "Expand all files", "Changes",
			func() -> void: current_page().session.stream_expand_all("changes"), PackedStringArray(),
			changes_streaming, changes_not_streaming)
	var has_shelf: Callable = func() -> bool:
		return repo_ready.call() and current_page().view == WorktreeView.View.SHELVES \
				and not current_page().changes().selected_shelf().is_empty()
	var no_shelf: Callable = _says("Select a shelf")
	Actions.register(&"shelf.restore", "Restore shelf", "Shelves",
			func() -> void: current_page().ops().restore_shelf(changes.call().selected_shelf()),
			PackedStringArray(), has_shelf, no_shelf)
	Actions.register(&"shelf.rename", "Rename shelf", "Shelves",
			func() -> void: changes.call().edit_shelf_name(),
			PackedStringArray(), has_shelf, no_shelf)
	Actions.register(&"shelf.discard", "Discard shelf…", "Shelves",
			func() -> void: current_page().ops().discard_shelf(changes.call().selected_shelf()),
			PackedStringArray(), has_shelf, no_shelf).list_key = "Delete"
	var has_shelf_file: Callable = func() -> bool:
		return has_shelf.call() and not _feedback.is_busy(current_page().session) \
				and not current_page().changes().selected_shelf_files().is_empty()
	var restore_file: ActionRegistry.Action = Actions.register(&"shelf.restore_file", "Restore file", "Shelves",
			func() -> void: current_page().ops().restore_shelf_files(changes.call().selected_shelf(), changes.call().selected_shelf_files()),
			PackedStringArray(), has_shelf_file, _says("Select a shelved file"))
	restore_file.dynamic_label = func() -> String:
		return tr("Restore files") if has_shelf.call() and current_page().changes().selected_shelf_files().size() > 1 else ""
	var discard_file: ActionRegistry.Action = Actions.register(&"shelf.discard_file", "Discard file", "Shelves",
			func() -> void: current_page().ops().discard_shelf_files(changes.call().selected_shelf(), changes.call().selected_shelf_files()),
			PackedStringArray(), has_shelf_file, _says("Select a shelved file"))
	discard_file.list_key = "Delete"
	discard_file.dynamic_label = func() -> String:
		return tr("Discard files") if has_shelf.call() and current_page().changes().selected_shelf_files().size() > 1 else ""
	Actions.register(&"shelf.undo_discard", "Undo shelf discard", "Shelves",
			func() -> void: current_page().ops().undo_shelf_discard(), PackedStringArray(),
			func() -> bool: return repo_ready.call() and current_page().session.can_undo_shelf_discard(),
			_says("No shelf discard to undo"))
	Actions.register(&"shelf.restore_left", "Restore changes left on this branch", "Shelves",
			func() -> void: current_page().ops().restore_shelf(changes.call().left_shelf()),
			PackedStringArray(),
			func() -> bool: return repo_ready.call() and not current_page().changes().left_shelf().is_empty(),
			_says("No changes left here"))
	Actions.register(&"shelf.move_other", "Move shelf to branch…", "Shelves",
			func() -> void: changes.call().pick_move_branch(), PackedStringArray(), has_shelf, no_shelf)
	Actions.register(&"shelf.restore_new_worktree", "Restore shelf in new worktree…", "Shelves",
			func() -> void: current_page().ops().restore_shelf_in_new_worktree(changes.call().selected_shelf()),
			PackedStringArray(),
			func() -> bool: return has_shelf.call() and not current_page().session.main_worktree().is_empty(),
			no_shelf)
	# All files mode: every file of the shelf in one scroll of cards.
	Actions.register(&"shelf.all_files", "Show all files of the shelf", "Shelves",
			func() -> void: _set_shelf_all_files(not Core.shelf_all_files()))
	var shelf_streaming: Callable = func() -> bool:
		return has_shelf.call() and current_page().changes().shelf_all_files()
	var shelf_not_streaming: Callable = func() -> String:
		return _or(_view_block(WorktreeView.View.SHELVES), "Turn on All files")
	Actions.register(&"shelf.collapse_all", "Collapse all files", "Shelves",
			func() -> void: current_page().session.stream_collapse_all("shelf"), PackedStringArray(),
			shelf_streaming, shelf_not_streaming)
	Actions.register(&"shelf.expand_all", "Expand all files", "Shelves",
			func() -> void: current_page().session.stream_expand_all("shelf"), PackedStringArray(),
			shelf_streaming, shelf_not_streaming)
	var commit: ActionRegistry.Action = Actions.register(&"changes.commit", "Commit", "Changes",
			func() -> void: changes.call().commit(), PackedStringArray(["Ctrl+Enter"]),
			func() -> bool:
				if not in_changes.call():
					return false
				var box: CommitBox = current_page().changes().commit_box()
				# Without a name and email, Commit opens Commit as….
				return box.can_commit() or box.needs_identity(),
			func() -> String:
				var page: RepoTab = current_page()
				return page.changes().commit_box().block_reason() if page != null and page.session != null 						else "No repository")
	commit.in_text_fields = true
	var commit_push: ActionRegistry.Action = Actions.register(&"changes.commit_push", "Commit and push", "Changes",
			func() -> void: changes.call().commit(true), PackedStringArray(["Ctrl+Shift+Enter"]),
			func() -> bool: return in_changes.call() and current_page().changes().commit_box().can_commit_push(),
			func() -> String:
				var page: RepoTab = current_page()
				return page.changes().commit_box().push_block_reason() if page != null and page.session != null \
						else "No repository")
	commit_push.in_text_fields = true
	Actions.register(&"changes.commit_empty", "Commit empty", "Changes",
			func() -> void: changes.call().commit_box().commit_empty(), PackedStringArray(),
			func() -> bool: return in_changes.call() and changes.call().commit_box().can_commit_empty(),
			func() -> String:
				var why: String = _view_block(WorktreeView.View.CHANGES)
				return why if not why.is_empty() else changes.call().commit_box().empty_block_reason())
	Actions.set_visible(&"changes.commit_empty", func() -> bool:
		return repo_ready.call() and changes.call().commit_box().offers_empty())
	Actions.register(&"changes.sign_off", "Sign off", "Changes",
			func() -> void: current_page().session.set_sign_off(not current_page().session.sign_off()),
			PackedStringArray(), repo_ready, _repo_block)
	Actions.set_checked(&"changes.sign_off", func() -> bool:
		return repo_ready.call() and current_page().session.sign_off())
	Actions.register(&"changes.commit_identity", "Commit as…", "Changes",
			func() -> void: changes.call().commit_box().open_identity(), PackedStringArray(),
			func() -> bool: return in_changes.call() and bool(changes.call().commit_box().identity().get("loaded", false)),
			func() -> String:
				var why: String = _view_block(WorktreeView.View.CHANGES)
				return why if not why.is_empty() else "Reading who commits here")
	# Commit profiles (UX.md Commit identity): the window, opened on the
	# profile in effect in this repository.
	var page_session: Callable = func() -> RepoSession:
		var page: RepoTab = current_page()
		return page.session if page != null else null
	var has_profiles_dir: Callable = func() -> bool: return not Core.profiles_dir().is_empty()
	Actions.register(&"changes.commit_profiles", "Commit profiles…", "Changes",
			func() -> void: profiles_dialog().open(page_session.call()), PackedStringArray(),
			has_profiles_dir, _says("Profiles need a config file"))
	var absorb_reason: Callable = func() -> String:
		var page: RepoTab = current_page()
		if page == null or page.session == null or not page.session.is_ready():
			return "No repository"
		var why: String = page.session.absorb_block_reason()
		if why.is_empty() and _feedback.is_busy(page.session):
			why = "Wait for the running operation"
		return why
	var absorb: ActionRegistry.Action = Actions.register(&"changes.absorb", "Absorb changes…", "Changes",
			func() -> void: current_page().ops().absorb(), PackedStringArray(["Ctrl+Alt+Enter"]),
			func() -> bool:
				return in_changes.call() and String(absorb_reason.call()).is_empty() and not _in_replace_field(),
			func() -> String:
				return "Switch to Changes" if String(absorb_reason.call()).is_empty() else String(absorb_reason.call()))
	absorb.in_text_fields = true


## Sync and worktree-wide actions; they run on the current worktree.
func _register_sync_actions() -> void:
	var is_ready: Callable = func() -> bool:
		var page: RepoTab = current_page()
		return page != null and page.session != null and page.session.is_ready()
	var session: Callable = func() -> RepoSession: return current_page().session
	var ops: Callable = func() -> RepoOps: return current_page().ops()
	var no_remote: Callable = func() -> String:
		if not is_ready.call():
			return "No repository"
		return "No remote (Repository → Remotes…)" \
				if session.call().remotes().is_empty() else ""
	var pull_reason: Callable = func() -> String:
		var why: String = String(no_remote.call())
		return why if not why.is_empty() else "No upstream branch"
	var push_reason: Callable = func() -> String:
		var why: String = String(no_remote.call())
		return why if not why.is_empty() else "No branch checked out"
	var can_pull: Callable = func() -> bool: return is_ready.call() and session.call().can_pull()
	var can_push: Callable = func() -> bool: return is_ready.call() and session.call().can_push()
	Actions.register(&"sync.sync", "Sync", "Sync", func() -> void: ops.call().sync(), PackedStringArray(["Ctrl+Shift+Y"]),
			func() -> bool: return is_ready.call() and session.call().can_fetch(), no_remote)
	Actions.register(&"sync.fetch", "Fetch", "Sync",
			func() -> void: ops.call().fetch(), PackedStringArray(["Ctrl+Shift+R"]),
			func() -> bool: return is_ready.call() and session.call().can_fetch(), no_remote)
	Actions.register(&"sync.pull", "Pull", "Sync",
			func() -> void: ops.call().pull(), PackedStringArray(["Ctrl+L"]), can_pull, pull_reason)
	for mode: String in ["ff-only", "merge", "rebase"]:
		var label: String = {"ff-only": "Pull, fast-forward only", "merge": "Pull and merge", "rebase": "Pull and rebase"}[mode]
		Actions.register(StringName("sync.pull_" + mode.replace("-", "_")), label, "Sync",
				func() -> void: ops.call().pull(mode), PackedStringArray(), can_pull, pull_reason)
	var behind: Callable = func() -> Array[Dictionary]:
		var none: Array[Dictionary] = []
		return session.call().fast_forward_candidates() if is_ready.call() else none
	var fast_forward: ActionRegistry.Action = Actions.register(&"sync.fast_forward_branches",
			"Fast-forward branches", "Sync", func() -> void: ops.call().fast_forward_branches(),
			PackedStringArray(), func() -> bool: return not (behind.call() as Array[Dictionary]).is_empty(),
			func() -> String: return _or(_repo_block(), "No branch is only behind its upstream"))
	fast_forward.dynamic_label = func() -> String:
		var list: Array[Dictionary] = behind.call()
		if list.size() == 1:
			return tr("Fast-forward %s") % String(list[0]["branch"])
		return tr("Fast-forward %d branches") % list.size() if list.size() > 1 else ""
	# Repository → Fast-forward ▸: all of them first (when there are several),
	# then a row per branch.
	_menu_bar.dynamic_menus["Fast-forward"] = func() -> Array:
		var list: Array[Dictionary] = behind.call()
		var rows: Array = []
		if list.size() > 1:
			rows.append({"label": tr("All %d branches") % list.size(), "icon": &"GitFastForward",
					"run": func() -> void: Actions.run_action(&"sync.fast_forward_branches")})
			rows.append({})
		for i: int in mini(list.size(), FAST_FORWARD_ROWS):
			var branch: String = String(list[i]["branch"])
			# The pull arrow in the behind pills' amber, then the count.
			rows.append({"label": "%s  %d" % [branch, int(list[i]["behind"])],
					"icon": AppTheme.tinted_icon(&"GitBehind", get_theme_color(&"behind_color", SyncCounts.THEME_TYPE)),
					"tooltip": tr("Up to %s") % String(list[i]["upstream"]),
					"run": func() -> void: ops.call().fast_forward_branches(PackedStringArray([branch]))})
		if list.size() > FAST_FORWARD_ROWS:
			rows.append({"label": tr("%d more") % (list.size() - FAST_FORWARD_ROWS), "disabled": true,
					"run": Callable()})
		return rows
	Actions.register(&"sync.push", "Push", "Sync",
			func() -> void: ops.call().push(), PackedStringArray(["Ctrl+P"]), can_push, push_reason)
	Actions.register(&"sync.force_push", "Force push…", "Sync",
			func() -> void: ops.call().force_push(), PackedStringArray(), can_push, push_reason)
	# Repository → Push ▸ (UX.md Sync): the branches only ahead of their
	# upstream, all of them first (when there are several), then a row each.
	var ahead: Callable = func() -> Array[Dictionary]:
		var none: Array[Dictionary] = []
		return session.call().push_candidates() if is_ready.call() else none
	var push_all: ActionRegistry.Action = Actions.register(&"sync.push_branches", "Push branches", "Sync",
			func() -> void:
				var names: PackedStringArray = []
				for entry: Dictionary in ahead.call():
					names.append(String(entry["branch"]))
				ops.call().push_branches(names),
			PackedStringArray(), func() -> bool: return not (ahead.call() as Array[Dictionary]).is_empty(),
			func() -> String: return _or(_repo_block(), "No branch is only ahead of its upstream"))
	push_all.dynamic_label = func() -> String:
		var list: Array[Dictionary] = ahead.call()
		if list.size() == 1:
			return tr("Push %s") % String(list[0]["branch"])
		return tr("Push %d branches") % list.size() if list.size() > 1 else ""
	_menu_bar.dynamic_menus["Push"] = func() -> Array:
		var list: Array[Dictionary] = ahead.call()
		var rows: Array = []
		if list.size() > 1:
			rows.append({"label": tr("All %d branches") % list.size(), "icon": &"GitPush",
					"run": func() -> void: Actions.run_action(&"sync.push_branches")})
			rows.append({})
		for i: int in mini(list.size(), FAST_FORWARD_ROWS):
			var branch: String = String(list[i]["branch"])
			# The push arrow in the ahead pills' colour, then the count.
			rows.append({"label": "%s  %d" % [branch, int(list[i]["ahead"])],
					"icon": AppTheme.tinted_icon(&"GitAhead", get_theme_color(&"ahead_color", SyncCounts.THEME_TYPE)),
					"tooltip": tr("To %s") % String(list[i]["upstream"]),
					"run": func() -> void: ops.call().push_branches(PackedStringArray([branch]))})
		if list.size() > FAST_FORWARD_ROWS:
			rows.append({"label": tr("%d more") % (list.size() - FAST_FORWARD_ROWS), "disabled": true,
					"run": Callable()})
		return rows
	_register_pull_request(&"sync.create_pr", "Sync",
			func() -> String: return session.call().current_branch() if is_ready.call() else "", _says(""))
	var versions: Callable = func() -> Dictionary: return ops.call().versions_sides() if is_ready.call() else {}
	Actions.register(&"sync.compare_versions", "Compare versions", "Sync",
			func() -> void:
				var sides: Dictionary = versions.call()
				if not sides.is_empty():
					current_view().open_compare(String(sides["old"]), String(sides["new"]), false, "versions"),
			PackedStringArray(), func() -> bool: return not versions.call().is_empty(),
			_says("The branch and its upstream have not diverged"))
	Actions.set_visible(&"sync.compare_versions", func() -> bool: return not versions.call().is_empty())
	Actions.register(&"sync.cancel", "Cancel the running git operation", "Sync",
			func() -> void: _feedback.cancel_latest(session.call()), PackedStringArray(),
			func() -> bool: return is_ready.call() and _feedback.is_busy(session.call()),
			func() -> String: return _or(_repo_block(), "Nothing running"))
	Actions.register(&"operation.abort", "Abort the operation in progress…", "Repository",
			func() -> void: ops.call().abort_operation(), PackedStringArray(),
			func() -> bool: return is_ready.call() and not session.call().operation().is_empty(),
			func() -> String: return _or(_repo_block(), "Nothing in progress"))
	var not_ready: Callable = _repo_block
	Actions.register(&"repo.open_terminal", "Open terminal here", "Repository",
			func() -> void: ops.call().open_terminal(), PackedStringArray(["Ctrl+Alt+T"]), is_ready, not_ready)
	Actions.register(&"repo.show_in_file_manager", "Show in file manager", "Repository",
			func() -> void: ops.call().show_in_file_manager(), PackedStringArray(), is_ready, not_ready)
	Actions.register(&"repo.remotes", "Remotes…", "Repository",
			func() -> void: remotes_dialog().open(ops.call(), current_page()), PackedStringArray(), is_ready, not_ready)
	Actions.register(&"repo.tags", "Tags…", "Repository",
			func() -> void: tags_dialog().open(ops.call(), current_page()), PackedStringArray(), is_ready, not_ready)
	# What finished work left over: branches, worktrees, remote branches and shelves.
	Actions.register(&"repo.clean_up", "Clean up…", "Repository",
			func() -> void: cleanup_dialog().open(ops.call()), PackedStringArray(),
			func() -> bool: return is_ready.call() and session.call().has_refs(),
			func() -> String: return _or(_repo_block(), "Loading the repository"))
	var patch_block: Callable = func() -> String:
		var block: String = _repo_block()
		return block if not block.is_empty() else String(session.call().apply_patch_block())
	Actions.register(&"repo.apply_patch", "Apply patch…", "Repository",
			func() -> void: ops.call().apply_patch(), PackedStringArray(),
			func() -> bool: return patch_block.call().is_empty(), patch_block)
	Actions.register(&"repo.ignore_rules", "Ignore rules…", "Repository",
			func() -> void: ignore_rules_dialog().open(current_page().changes().ignore_ops()), PackedStringArray(),
			is_ready, not_ready)
	Actions.register(&"edit.operation_log", "Operation log…", "Edit",
			func() -> void: operation_log_dialog().open(ops.call()), PackedStringArray(), is_ready, not_ready)
	Actions.register(&"oplog.restore", "Restore to before this…", "Edit",
			func() -> void: operation_log_dialog().restore_selected(), PackedStringArray(),
			func() -> bool:
				var oplog: Node = _made_or_null(&"operation_log")
				return oplog != null and String(oplog.call(&"restore_block")).is_empty(),
			func() -> String:
				var oplog: Node = _made_or_null(&"operation_log")
				return String(oplog.call(&"restore_block")) if oplog != null else "Open the operation log")
	Actions.set_visible(&"oplog.restore", func() -> bool:
		var oplog: Window = _made_or_null(&"operation_log") as Window
		return oplog != null and oplog.visible)
	Actions.register(&"repo.folded_files", "Folded files…", "Repository",
			func() -> void: folded_files_dialog().open(current_page().session), PackedStringArray(),
			is_ready, not_ready)
	var fold_file: ActionRegistry.Action = Actions.register(&"folded.fold_file", "Fold file…", "Repository",
			func() -> void: fold_file_form().open(current_page().session, fold_paths()), PackedStringArray(),
			func() -> bool: return is_ready.call() and not fold_paths().is_empty(),
			_says("Select a file that isn't conflicted"))
	fold_file.dynamic_label = func() -> String:
		if not _tree_folder().is_empty():
			return tr("Fold folder…")
		var count: int = fold_paths().size()
		return tr("Fold %d files…") % count if count > 1 else ""
	# A Folded files group's header menu: the header under the cursor.
	Actions.register(&"folded.off_here", "Stop folding here", "Repository",
			func() -> void:
				var group: String = folded_header()
				var error: String = current_page().session.fold_off_here(group)
				if not error.is_empty():
					_toasts.show_toast("Cannot save Folded files", error),
			PackedStringArray(),
			func() -> bool: return is_ready.call() and not folded_header().is_empty(),
			_says("Select a folded group"))


## Branch, tag and commit actions. They act on the ref of a context menu or
## the history's commit (`RepoTab.ref_target` / `commit_target`), else on HEAD.
func _register_branch_actions() -> void:
	var is_ready: Callable = func() -> bool:
		var page: RepoTab = current_page()
		return page != null and page.session != null and page.session.is_ready()
	var ops: Callable = func() -> RepoOps: return current_page().ops()
	var ref: Callable = func() -> Dictionary:
		return current_page().ref_target() if is_ready.call() else {}
	var commit: Callable = func() -> Dictionary:
		return current_page().commit_target() if is_ready.call() else {}
	var ref_is: Callable = func(type: String) -> bool: return String(ref.call().get("type", "")) == type
	# A local branch: the menu's, else the checked-out one.
	var branch: Callable = func() -> String:
		var target: Dictionary = ref.call()
		if not target.is_empty():
			return String(target["short"]) if String(target["type"]) == "branch" else ""
		return current_page().session.current_branch() if is_ready.call() else ""
	var has_head: Callable = func() -> bool:
		return is_ready.call() and not String(current_page().session.status().get("oid", "")).is_empty()

	Actions.register(&"branch.switch", "Switch branch…", "Branches",
			func() -> void: current_view().open_branches(), PackedStringArray(["Ctrl+B"]), is_ready, _repo_block)
	Actions.register(&"branch.new", "New branch…", "Branches",
			func() -> void:
				var start: Array = _start_point(ref.call(), commit.call())
				ops.call().new_branch(start[0], start[1]),
			PackedStringArray(["Ctrl+Shift+N"]), has_head, _says("No commits yet"))
	Actions.register(&"branch.checkout", "Check out", "Branches",
			func() -> void:
				var target: Dictionary = ref.call()
				if not String(target.get("worktree", "")).is_empty():
					current_page().show_worktree(String(target["worktree"]))
				elif String(target["type"]) == "remote":
					ops.call().checkout_remote(String(target["name"]))
				else:
					ops.call().checkout_branch(String(target["short"])),
			PackedStringArray(),
			func() -> bool:
				return ref_is.call("remote") or (ref_is.call("branch") and not bool(ref.call()["is_head"])),
			func() -> String: return "Already checked out" if ref_is.call("branch") else "Select a branch")
	# One click (UX.md): the branch in a new worktree, with the setup.
	Actions.register(&"branch.new_worktree", "Open in new worktree", "Branches",
			func() -> void: ops.call().open_in_new_worktree(ref.call()), PackedStringArray(),
			func() -> bool:
				return (ref_is.call("branch") or ref_is.call("remote")) \
						and not current_page().session.main_worktree().is_empty() \
						and not ops.call().new_worktree_spec(ref.call()).is_empty(),
			_says("Already in a worktree"))
	Actions.register(&"branch.rename", "Rename branch…", "Branches",
			func() -> void: ops.call().rename_branch(branch.call()), PackedStringArray(["F2"]),
			func() -> bool: return not String(branch.call()).is_empty(), _says("No branch checked out"))
	# The menu's branch, else the checked-out one. Deleting the branch checked
	# out here switches to the base's branch first; one checked out in a
	# linked worktree goes with its worktree (see `RepoOps.branch_delete_block`).
	var delete_block: Callable = func() -> String:
		var target: String = branch.call()
		if target.is_empty():
			return tr("No branch checked out")
		return ops.call().branch_delete_block(target)
	Actions.register(&"branch.delete", "Delete branch…", "Branches",
			func() -> void: ops.call().delete_branch(branch.call()), PackedStringArray(),
			func() -> bool:
				return (ref.call().is_empty() or ref_is.call("branch")) and is_ready.call() \
						and String(delete_block.call()).is_empty(),
			delete_block)
	Actions.register(&"branch.delete_remote", "Delete remote branch…", "Branches",
			func() -> void: ops.call().delete_remote_branch(String(ref.call()["short"])), PackedStringArray(),
			func() -> bool: return ref_is.call("remote") and not String(ref.call()["short"]).ends_with("/HEAD"),
			func() -> String:
				return "Select a remote branch" if not ref_is.call("remote") else "The remote's HEAD can't be deleted")
	Actions.register(&"branch.set_upstream", "Set upstream…", "Branches",
			func() -> void: ops.call().set_upstream(branch.call()), PackedStringArray(),
			func() -> bool: return not String(branch.call()).is_empty() and not current_page().session.remotes().is_empty(),
			_says("No remote branches"))
	# Push one local branch, checked out or not: to its upstream, or published.
	var push_plan: Callable = func() -> Dictionary:
		var local: String = branch.call()
		return current_page().session.branch_push_plan(PackedStringArray([local])) if not local.is_empty() else {}
	var push: ActionRegistry.Action = Actions.register(&"branch.push", "Push branch", "Branches",
			func() -> void: ops.call().push_branches(PackedStringArray([branch.call()])), PackedStringArray(),
			func() -> bool: return not (push_plan.call().get("items", []) as Array).is_empty(),
			func() -> String:
				if String(branch.call()).is_empty():
					return _or(_repo_block(), "Select a branch")
				var skipped: Array = push_plan.call().get("skipped", []) as Array
				return RepoOps.push_block(skipped[0] if not skipped.is_empty() else {}))
	push.visible = func() -> bool: return ref.call().is_empty() or ref_is.call("branch")
	push.dynamic_label = func() -> String: return RepoOps.push_label(push_plan.call())
	# A branch's menu (local or remote), else the checked-out branch.
	_register_pull_request(&"branch.create_pr", "Branches", func() -> String:
		var target: Dictionary = ref.call()
		if target.is_empty():
			return current_page().session.current_branch() if is_ready.call() else ""
		return String(target["short"]) if String(target["type"]) in ["branch", "remote"] else "", _says(""))
	Actions.register(&"tag.new", "New tag…", "Tags",
			func() -> void:
				var start: Array = _start_point(ref.call(), commit.call())
				ops.call().new_tag(start[0], start[1]),
			PackedStringArray(), has_head, func() -> String: return _or(_repo_block(), "No commits yet"))
	# A tag the remote has at another commit: a push would be refused (no force).
	var tag_differs: Callable = func() -> bool:
		return ref_is.call("tag") \
				and current_page().session.tag_on_remote(String(ref.call()["short"])) == "different"
	Actions.register(&"tag.push", "Push tag", "Tags",
			func() -> void: ops.call().push_tag(String(ref.call()["short"])), PackedStringArray(),
			func() -> bool:
				return ref_is.call("tag") and not current_page().session.default_remote().is_empty() \
						and not tag_differs.call(),
			func() -> String:
				if not ref_is.call("tag"):
					return "Select a tag"
				var remote: String = current_page().session.default_remote()
				if remote.is_empty():
					return "No remote (Repository → Remotes…)"
				return tr("%s has %s at another commit") % [remote, String(ref.call()["short"])])
	# A tag the remote has at the same commit needs no push (unknown until a fetch).
	Actions.set_visible(&"tag.push", func() -> bool:
		return not ref_is.call("tag") \
				or current_page().session.tag_on_remote(String(ref.call()["short"])) != "same")
	Actions.register(&"tag.push_all", "Push all tags…", "Tags",
			func() -> void: ops.call().push_all_tags(), PackedStringArray(),
			func() -> bool: return is_ready.call() and not current_page().session.local_only_tags().is_empty(),
			func() -> String:
				if not _repo_block().is_empty():
					return _repo_block()
				var session: RepoSession = current_page().session
				var remote: String = session.default_remote()
				if remote.is_empty():
					return "No remote (Repository → Remotes…)"
				if not session.remote_tags_known():
					return tr("Fetch to see %s's tags") % remote
				return tr("Every tag is on %s") % remote)
	Actions.register(&"tag.delete", "Delete tag…", "Tags",
			func() -> void: ops.call().delete_tag(String(ref.call()["short"])), PackedStringArray(),
			func() -> bool: return ref_is.call("tag"), _says("Select a tag"))
	# Repository → Tags…'s rows: a local tag's commit in History (the
	# window closes), and a tag only the remote has (`remote_tag`).
	var show_tag: ActionRegistry.Action = Actions.register(&"tag.show_in_history", "Show in History", "Tags",
			func() -> void:
				var tags: Window = _made_or_null(&"tags") as Window
				if tags != null:
					tags.hide()
				current_page().active_view().show_in_history(String(ref.call()["commit"]), false),
			PackedStringArray(), func() -> bool: return ref_is.call("tag"), _says("Select a tag in Tags…"))
	show_tag.hidden = true
	Actions.set_visible(&"tag.show_in_history", func() -> bool: return ref_is.call("tag"))
	var fetch_tag: ActionRegistry.Action = Actions.register(&"tag.fetch", "Fetch tag", "Tags",
			func() -> void: ops.call().fetch_tag(String(ref.call()["short"])), PackedStringArray(),
			func() -> bool: return ref_is.call("remote_tag"), _says("Select a tag only the remote has"))
	fetch_tag.hidden = true
	Actions.set_visible(&"tag.fetch", func() -> bool: return ref_is.call("remote_tag"))
	var delete_remote_tag: ActionRegistry.Action = Actions.register(&"tag.delete_remote", "Delete tag on the remote…",
			"Tags", func() -> void: ops.call().delete_remote_tag(String(ref.call()["short"])), PackedStringArray(),
			func() -> bool: return ref_is.call("remote_tag"), _says("Select a tag only the remote has"))
	delete_remote_tag.hidden = true
	delete_remote_tag.dynamic_label = func() -> String:
		var remote: String = current_page().session.default_remote() if is_ready.call() else ""
		return tr("Delete on %s…") % remote if not remote.is_empty() else ""
	Actions.set_visible(&"tag.delete_remote", func() -> bool: return ref_is.call("remote_tag"))
	# Commit actions take the history's commit, or a tag's.
	var target_commit: Callable = func() -> Dictionary:
		var target: Dictionary = ref.call()
		if String(target.get("type", "")) == "tag":
			return {"hash": String(target["commit"]), "subject": String(target["short"])}
		return commit.call() if target.is_empty() else {}
	var not_head: Callable = func() -> bool:
		var target: Dictionary = target_commit.call()
		return not target.is_empty() \
				and String(target["hash"]) != String(current_page().session.status().get("oid", ""))
	# The commit acted on in History, else (in Changes) the last one.
	var amend_target: Callable = func() -> Dictionary:
		var target: Dictionary = commit.call()
		if target.is_empty() and is_ready.call() and current_page().view == WorktreeView.View.CHANGES:
			return current_page().changes().commit_box().amend_target()
		return target
	var amends_head: Callable = func() -> bool:
		var target: Dictionary = amend_target.call()
		return not target.is_empty() \
				and String(target.get("hash", "")) == String(current_page().session.status().get("oid", ""))
	var amend: ActionRegistry.Action = Actions.register(&"commit.amend", "Amend…", "History",
			func() -> void:
				var target: Dictionary = amend_target.call()
				current_page().show_view(WorktreeView.View.CHANGES)
				current_page().changes().begin_amend(target),
			PackedStringArray(["Ctrl+Shift+A"]),
			func() -> bool:
				return is_ready.call() and amends_head.call() \
						and not _feedback.is_busy(current_page().session) \
						and current_page().changes().commit_box().can_amend(),
			func() -> String:
				var why: String = _repo_block()
				if not why.is_empty():
					return why
				var in_changes_view: bool = current_page().view == WorktreeView.View.CHANGES
				if not in_changes_view and not amends_head.call():
					return "Select HEAD in History"
				why = current_page().changes().commit_box().amend_block_reason()
				return why if not why.is_empty() else "Wait for the running operation")
	# From Changes the message field usually has the focus.
	amend.in_text_fields = true
	Actions.set_visible(&"commit.amend", func() -> bool:
		return is_ready.call() and (current_page().view == WorktreeView.View.CHANGES or amends_head.call()))
	Actions.register(&"commit.checkout", "Check out commit (detached)…", "History",
			func() -> void: ops.call().checkout_commit(String(target_commit.call()["hash"]), String(target_commit.call()["subject"])),
			PackedStringArray(), not_head,
			func() -> String: return "Select a commit in History" if target_commit.call().is_empty() else "Already checked out")
	Actions.register(&"commit.new_worktree", "New worktree here…", "History",
			func() -> void:
				var target: Dictionary = target_commit.call()
				ops.call().new_worktree_at(String(target["hash"]), String(target["subject"])),
			PackedStringArray(),
			func() -> bool:
				return not target_commit.call().is_empty() and not current_page().session.main_worktree().is_empty(),
			func() -> String:
				return "Select a commit in History" if target_commit.call().is_empty() else "Loading worktrees")
	Actions.register(&"commit.cherry_pick", "Cherry-pick commit…", "History",
			func() -> void:
				var target: Dictionary = target_commit.call()
				ops.call().cherry_pick(String(target["hash"]), String(target["subject"])),
			PackedStringArray(),
			func() -> bool: return not_head.call() and current_page().session.operation().is_empty(),
			func() -> String:
				if target_commit.call().is_empty():
					return "Select a commit in History"
				if not current_page().session.operation().is_empty():
					return "Finish the operation in progress first"
				var head: String = current_page().session.current_branch()
				return tr("Already in %s") % (head if not head.is_empty() else "HEAD"))
	# Revert takes a commit HEAD has; Reset to here any commit but HEAD.
	var revert_block: Callable = func() -> String:
		var target: Dictionary = target_commit.call()
		var why: String = _commit_op_block(is_ready, target)
		if why.is_empty() and not bool(target.get("in_head", true)):
			var here: String = current_page().session.current_branch()
			return TranslationServer.translate("Not in %s") % (here if not here.is_empty() else "HEAD")
		return why
	Actions.register(&"commit.revert", "Revert commit…", "History",
			func() -> void:
				var target: Dictionary = target_commit.call()
				ops.call().revert(String(target["hash"]), String(target["subject"])),
			PackedStringArray(), func() -> bool: return String(revert_block.call()).is_empty(), revert_block)
	var reset_block: Callable = func() -> String:
		var target: Dictionary = target_commit.call()
		var why: String = _commit_op_block(is_ready, target)
		if why.is_empty() and not not_head.call():
			return "Already here"
		return why
	Actions.register(&"commit.reset", "Reset branch to here…", "History",
			func() -> void: ops.call().reset_to(target_commit.call()),
			PackedStringArray(), func() -> bool: return String(reset_block.call()).is_empty(), reset_block)
	Actions.register(&"commit.copy_hash", "Copy commit hash", "History",
			func() -> void: ops.call().copy_hash(String(target_commit.call()["hash"])),
			PackedStringArray(),
			func() -> bool: return not target_commit.call().is_empty(), _says("Select a commit in History"))
	var patch_block: Callable = func() -> String:
		var target: Dictionary = commit.call()
		if target.is_empty():
			return "Select a commit in History"
		if not current_page().history().selected_pair().is_empty():
			return "Compare the commits to save a patch"
		if bool(target.get("merge", false)):
			return "Merge commits can't be saved as a patch"
		return ""
	Actions.register(&"commit.save_patch", "Save commit as patch…", "History",
			func() -> void:
				var target: Dictionary = commit.call()
				var oids: PackedStringArray = PackedStringArray([String(target["hash"])])
				var session: RepoSession = current_page().session
				ops.call().save_patch(Core.patch_file_name("commit", String(target["subject"]), ""),
						func(out: String) -> int: return session.save_commits_patch(oids, out)),
			PackedStringArray(), func() -> bool: return String(patch_block.call()).is_empty(), patch_block)
	_register_rewrite(is_ready, ops, commit)
	_register_several(is_ready, ops)
	_register_copy_and_web(is_ready, ref, commit)


## Why Revert or Reset to here cannot run on `target` (English,
## translated where shown), or "" when nothing stands in the way.
func _commit_op_block(is_ready: Callable, target: Dictionary) -> String:
	if not is_ready.call() or target.is_empty():
		return "Select a commit in History"
	var session: RepoSession = current_page().session
	if not session.operation().is_empty():
		return "Finish the operation in progress first"
	if _feedback.is_busy(session):
		return "Wait for the running operation"
	return ""


## History editing (UX.md History editing): Rewrite ▸ in History's commit
## menu. Each action is greyed with its reason where it cannot run.
func _register_rewrite(is_ready: Callable, ops: Callable, commit: Callable) -> void:
	for entry: Array in [[&"commit.reword", "Reword commit…", "reword", PackedStringArray()],
			[&"commit.squash", "Squash commit down…", "squash", PackedStringArray()],
			[&"commit.move_up", "Move commit up", "move_up", PackedStringArray(["Ctrl+Alt+Up"])],
			[&"commit.move_down", "Move commit down", "move_down", PackedStringArray(["Ctrl+Alt+Down"])],
			[&"commit.drop", "Drop commit…", "drop", PackedStringArray()]]:
		var action: String = entry[2]
		var check: Callable = func() -> Dictionary: return _rewrite_check(is_ready, commit, action)
		Actions.register(entry[0], entry[1], "History",
				func() -> void: ops.call().rewrite_commit(commit.call(), action), entry[3],
				func() -> bool: return bool(check.call().get("ok", false)))
		Actions.get_action(entry[0]).reason = func() -> String: return String(check.call().get("why", ""))
	# Rewording in place: History's details, unpushed commits only (a click on
	# the summary or message runs it too).
	var inline_check: Callable = func() -> Dictionary:
		var check: Dictionary = _rewrite_check(is_ready, commit, "reword")
		if bool(check.get("ok", false)) and int(check.get("pushed", 0)) > 0:
			return {"why": "Pushed: use Reword commit…"}
		return check
	Actions.register(&"commit.reword_inline", "Reword in place", "History",
			func() -> void: current_view().history().details().header().begin_edit(), PackedStringArray(),
			func() -> bool: return bool(inline_check.call().get("ok", false)),
			func() -> String: return String(inline_check.call().get("why", "")))
	var absorb_check: Callable = func() -> Dictionary: return _rewrite_check(is_ready, commit, "fixup")
	Actions.register(&"commit.absorb", "Absorb commit…", "History",
			func() -> void: ops.call().absorb(commit.call()), PackedStringArray(),
			func() -> bool: return bool(absorb_check.call().get("ok", false)),
			func() -> String: return String(absorb_check.call().get("why", "")))
	# The ticked changes go in: what Commit would commit.
	var fold_check: Callable = func() -> Dictionary:
		var check: Dictionary = _rewrite_check(is_ready, commit, "drop")
		if bool(check.get("ok", false)):
			var why: String = current_page().session.absorb_block_reason()
			if not why.is_empty():
				return {"why": why}
		return check
	Actions.register(&"commit.fold_in", "Fold changes into commit", "History",
			func() -> void: ops.call().fold_in(commit.call()), PackedStringArray(),
			func() -> bool: return bool(fold_check.call().get("ok", false)),
			func() -> String: return String(fold_check.call().get("why", "")))


## Several selected commits: squash them into the oldest, or cherry-pick them
## (UX.md History editing). Hidden from menus with fewer than two selected.
func _register_several(is_ready: Callable, ops: Callable) -> void:
	var count: Callable = func() -> int:
		return current_view().history().selected_count() if is_ready.call() \
				and current_page().view == WorktreeView.View.HISTORY else 0
	var several: Callable = func() -> bool: return count.call() > 1
	var picked: Callable = func() -> Array[Dictionary]: return current_view().history().selected_commits()
	# Why neither can run (English, translated where shown), or "".
	var block: Callable = func() -> String:
		if not several.call():
			return "Ctrl+click a second commit"
		var session: RepoSession = current_page().session
		if not session.operation().is_empty():
			return "Finish the operation in progress first"
		if _feedback.is_busy(session):
			return "Wait for the running operation"
		return "Too many commits selected" if count.call() > HistoryDrag.MAX_COMMITS else ""
	var squash_block: Callable = func() -> String:
		var why: String = block.call()
		if not why.is_empty():
			return why
		var session: RepoSession = current_page().session
		if session.current_branch().is_empty():
			return "No branch checked out"
		var commits: Array[Dictionary] = picked.call()
		if commits.any(func(c: Dictionary) -> bool: return not bool(c["in_head"])):
			return TranslationServer.translate("Not on %s") % session.current_branch()
		var target: Dictionary = commits.pop_back()
		var check: Dictionary = session.arrange_check(RepoOps.oids_of(commits), "into", String(target["hash"]))
		return "" if bool(check.get("ok", false)) else RepoOps.rewrite_block(String(check.get("reason", "")))
	var pick_block: Callable = func() -> String:
		var why: String = block.call()
		if not why.is_empty():
			return why
		var commits: Array[Dictionary] = picked.call()
		if commits.all(func(c: Dictionary) -> bool: return bool(c["in_head"])):
			var head: String = current_page().session.current_branch()
			return TranslationServer.translate("Already in %s") % (head if not head.is_empty() else "HEAD")
		if commits.any(func(c: Dictionary) -> bool: return bool(c["merge"])):
			return "Cherry-pick a merge commit alone"
		return ""
	Actions.register(&"commit.squash_selected", "Squash commits…", "History",
			func() -> void:
				var commits: Array[Dictionary] = picked.call()
				var target: Dictionary = commits.pop_back()
				ops.call().arrange_commits(commits, "into", target),
			PackedStringArray(), func() -> bool: return String(squash_block.call()).is_empty(), squash_block)
	Actions.register(&"commit.cherry_pick_selected", "Cherry-pick commits…", "History",
			func() -> void:
				var commits: Array[Dictionary] = picked.call()
				commits.reverse()
				ops.call().pick_commits(commits),
			PackedStringArray(), func() -> bool: return String(pick_block.call()).is_empty(), pick_block)
	for entry: Array in [[&"commit.squash_selected", "Squash %d commits…"],
			[&"commit.cherry_pick_selected", "Cherry-pick %d commits…"]]:
		var action: ActionRegistry.Action = Actions.get_action(entry[0])
		var text: String = entry[1]
		action.dynamic_label = func() -> String:
			return TranslationServer.translate(text) % count.call() if several.call() else ""
		action.palette_dynamic = true
		Actions.set_visible(entry[0], several)
	Actions.set_visible(&"commit.cherry_pick", func() -> bool: return not several.call())


## `RepoSession.rewrite_check` for the menu's commit, with `why` (English,
## translated where shown) when it cannot run.
func _rewrite_check(is_ready: Callable, commit: Callable, action: String) -> Dictionary:
	var target: Dictionary = commit.call()
	if not is_ready.call() or target.is_empty():
		return {"why": "Select a commit in History"}
	var session: RepoSession = current_page().session
	if not session.operation().is_empty():
		return {"why": "Finish the operation in progress first"}
	if session.current_branch().is_empty():
		return {"why": "No branch checked out"}
	if not bool(target.get("in_head", true)):
		return {"why": TranslationServer.translate("Not on %s") % session.current_branch()}
	if _feedback.is_busy(session):
		return {"why": "Wait for the running operation"}
	var check: Dictionary = session.rewrite_check(String(target["hash"]), action)
	if bool(check.get("ok", false)):
		return check
	check["why"] = RepoOps.rewrite_block(String(check.get("reason", "")))
	return check


## Copy ▸ and Open on <host> for a commit, a branch or tag, and the
## file a diff shows.
func _register_copy_and_web(is_ready: Callable, ref: Callable, commit: Callable) -> void:
	var session: Callable = func() -> RepoSession: return current_page().session
	var has_commit: Callable = func() -> bool: return not commit.call().is_empty()
	var no_commit: Callable = _says("Select a commit in History")
	Actions.register(&"commit.copy_short_hash", "Copy short commit hash", "History",
			func() -> void: _copy(ShortHash.of(String(commit.call()["hash"]))), PackedStringArray(), has_commit,
			no_commit)
	Actions.register(&"commit.copy_subject", "Copy commit subject", "History",
			func() -> void: _copy(String(commit.call()["subject"])), PackedStringArray(), has_commit, no_commit)
	# The message is the loaded commit's: the menu's commit is the selected one.
	var message: Callable = func() -> String:
		if not has_commit.call():
			return ""
		var info: Dictionary = session.call().commit_info()
		if String(info.get("oid", "")) != String(commit.call()["hash"]):
			return ""
		var body: String = String(info["body"]).strip_edges()
		return String(info["summary"]) + ("\n\n" + body if not body.is_empty() else "")
	Actions.register(&"commit.copy_message", "Copy commit message", "History",
			func() -> void: _copy(message.call()), PackedStringArray(),
			func() -> bool: return not message.call().is_empty(), _says("Commit still loading"))
	var ref_name: Callable = func() -> String:
		var target: Dictionary = ref.call()
		return String(target.get("short", "")) if String(target.get("type", "")) != "worktree" else ""
	Actions.register(&"branch.copy_name", "Copy branch name", "Branches",
			func() -> void: _copy(ref_name.call()), PackedStringArray(),
			func() -> bool: return not ref_name.call().is_empty(), _says("Select a branch or tag"))
	Actions.set_visible(&"branch.copy_name", func() -> bool: return not ref_name.call().is_empty())
	# Open on <host>: shown only where the remote is on a known host.
	var commit_page: Callable = func() -> Dictionary:
		return session.call().commit_web_page(String(commit.call()["hash"]), "") if has_commit.call() else {}
	_register_web(&"commit.open_web", "Open commit on the web", "History", commit_page,
			func() -> String: return "Select a commit in History" if not has_commit.call() else "")
	var ref_page: Callable = func() -> Dictionary:
		var full: String = _ref_full_name(ref.call())
		return session.call().ref_web_page(full) if is_ready.call() and not full.is_empty() else {}
	_register_web(&"branch.open_web", "Open branch on the web", "Branches", ref_page,
			func() -> String: return "Select a branch or tag" if _ref_full_name(ref.call()).is_empty() else "")
	var file_page: Callable = func() -> Dictionary:
		var page: RepoTab = current_page()
		var path: String = _open_path()
		if path.is_empty():
			return {}
		var oid: String = ""
		match page.view:
			WorktreeView.View.HISTORY:
				oid = String(page.session.commit_info().get("oid", ""))
			WorktreeView.View.FILE:
				oid = page.active_view().file_view().target_commit()
			WorktreeView.View.FILES:
				if page.active_view().files_view().is_shelf():
					return {}
				oid = page.active_view().files_view().version_oid()
		return page.session.commit_web_page(oid, path) if not oid.is_empty() else {}
	_register_web(&"diff.open_web", "Open file on the web", "View", file_page,
			func() -> String: return "Select a file" if _open_path().is_empty() else "")
	# The file or folder: from the top of the worktree, as the filters match
	# it, or in full.
	var has_path: Callable = func() -> bool: return not _tree_folder().is_empty() or not _menu_path().is_empty()
	Actions.register(&"diff.copy_path", "Copy file path", "View",
			func() -> void: _copy(_tree_folder() + "/" if not _tree_folder().is_empty() else _menu_path()),
			PackedStringArray(), has_path, _says("Select a file"))
	Actions.register(&"diff.copy_full_path", "Copy full file path", "View",
			func() -> void:
				_copy(current_page().session.toplevel().path_join(_tree_folder() if not _tree_folder().is_empty()
						else _menu_path())),
			PackedStringArray(), has_path, _says("Select a file"))
	# The file the diff shows (a commit's, Compare's or a shelf's too), where
	# the working copy still has it.
	Actions.register(&"diff.show_file", "Show file in file manager", "View",
			func() -> void: current_page().ops().show_in_file_manager(_open_file_on_disk()), PackedStringArray(),
			func() -> bool: return not _shows_other_version() and ChangesView.is_on_disk(_open_file_on_disk()),
			func() -> String:
				if _open_path().is_empty():
					return "Select a file"
				return "Not the working copy" if _shows_other_version() else NOT_ON_DISK)


## Repository → Remotes… (UX.md): Add remote…, and the actions of a remote's
## row, run with the row as the menu's target (`{type: remote_repo, short}`,
## `RepoTab.ref_scope`); they are hidden from the palette.
func _register_remote_actions() -> void:
	var is_ready: Callable = func() -> bool:
		var page: RepoTab = current_page()
		return page != null and page.session != null and page.session.is_ready()
	var ops: Callable = func() -> RepoOps: return current_page().ops()
	var remote: Callable = func() -> String:
		var target: Dictionary = current_page().ref_target() if is_ready.call() else {}
		return String(target.get("short", "")) if String(target.get("type", "")) == "remote_repo" else ""
	var picked: Callable = func() -> bool: return not String(remote.call()).is_empty()
	var pick: Callable = _says("Select a remote in Remotes…")
	Actions.register(&"remote.add", "Add remote…", "Repository",
			func() -> void: ops.call().add_remote(), PackedStringArray(), is_ready, _repo_block)
	for entry: Array in [[&"remote.fetch", "Fetch remote", func(remote_name: String) -> void: ops.call().fetch_remote(remote_name)],
			[&"remote.change_url", "Change remote URL…", func(remote_name: String) -> void: ops.call().edit_remote_url(remote_name)],
			[&"remote.push_url", "Set push URL…", func(remote_name: String) -> void: ops.call().edit_push_url(remote_name)],
			[&"remote.rename", "Rename remote…", func(remote_name: String) -> void: ops.call().rename_remote(remote_name)],
			[&"remote.remove", "Remove remote…", func(remote_name: String) -> void: ops.call().remove_remote(remote_name)],
			[&"remote.copy_url", "Copy remote URL", func(remote_name: String) -> void: _copy(ops.call().remote_url(remote_name))]]:
		var run: Callable = entry[2]
		var action: ActionRegistry.Action = Actions.register(entry[0], entry[1], "Repository",
				func() -> void: run.call(String(remote.call())), PackedStringArray(), picked, pick)
		action.hidden = true
		action.visible = picked
	var remote_page: Callable = func() -> Dictionary:
		return current_page().session.remote_web_page(String(remote.call())) if picked.call() else {}
	_register_web(&"remote.open_web", "Open remote on the web", "Repository", remote_page,
			func() -> String: return "" if picked.call() else "Select a remote in Remotes…")
	Actions.get_action(&"remote.open_web").hidden = true
	# Web pages ▸: which kind of host a remote is on (empty: its name decides).
	var web_host: Callable = func() -> String:
		return String(ops.call().remote_info(String(remote.call())).get("web_host", "")) if picked.call() else ""
	# Not for a local path: no setting gives it pages.
	var may_have_pages: Callable = func() -> bool:
		return picked.call() and bool(ops.call().remote_info(String(remote.call())).get("web_pages", false))
	for entry: Array in [["", "Automatic"], ["github", "GitHub"], ["gitlab", "GitLab"], ["gitea", "Gitea / Forgejo"],
			["none", "None"]]:
		var kind: String = entry[0]
		var id: StringName = StringName("remote.web_host_" + (kind if not kind.is_empty() else "auto"))
		var host_action: ActionRegistry.Action = Actions.register(id, "Web pages: " + String(entry[1]), "Repository",
				func() -> void: ops.call().set_remote_web_host(String(remote.call()), kind), PackedStringArray(),
				picked, pick)
		host_action.hidden = true
		host_action.visible = may_have_pages
		Actions.set_checked(id, func() -> bool: return web_host.call() == kind, true)


## An action that opens the page `page` returns (`{host, url}`), labelled
## "Open on <host>" and shown only when there is one. Disabled, it says
## `missing` (what to select), else that no known host has a page for it.
func _register_web(id: StringName, label: String, category: String, page: Callable, missing: Callable) -> void:
	var action: ActionRegistry.Action = Actions.register(id, label, category,
			func() -> void: OS.shell_open(String(page.call()["url"])), PackedStringArray(),
			func() -> bool: return page.call().has("url"),
			func() -> String: return _or(_or(_repo_block(), String(missing.call())), "Not pushed to a known host"))
	action.visible = func() -> bool: return page.call().has("url")
	action.dynamic_label = func() -> String:
		var found: Dictionary = page.call()
		return tr("Open on %s") % String(found["host"]) if found.has("host") else ""
	action.family_label = func() -> String: return String(page.call().get("host", ""))


## Create pull request (Create merge request on GitLab) for the branch
## `branch` returns into the base `base` returns (empty: its stack parent,
## else the default branch): shown where its remote has web pages, greyed
## while the branch is behind or diverged; it pushes first what the page
## needs and says so in its label.
func _register_pull_request(id: StringName, category: String, branch: Callable, base: Callable) -> void:
	var pr: Callable = func() -> Dictionary:
		var page: RepoTab = current_page()
		if page == null or page.session == null or not page.session.is_ready():
			return {}
		var head: String = branch.call()
		return page.session.pull_request(head, String(base.call())) if not head.is_empty() else {}
	var action: ActionRegistry.Action = Actions.register(id, "Create merge request", category,
			func() -> void: current_page().ops().create_pull_request(String(branch.call()), String(base.call())),
			PackedStringArray(),
			func() -> bool:
				var found: Dictionary = pr.call()
				return not found.is_empty() and (found["blocked"] as Dictionary).is_empty(),
			func() -> String:
				var found: Dictionary = pr.call()
				if found.is_empty():
					return _or(_repo_block(), "Not on a known host")
				return RepoOps.push_block(found["blocked"]))
	action.visible = func() -> bool: return not pr.call().is_empty()
	action.dynamic_label = func() -> String:
		var found: Dictionary = pr.call()
		return RepoOps.pull_request_label(found) if not found.is_empty() else ""


## The full name (`refs/heads/x`) of a ref menu's target, "" for a worktree.
static func _ref_full_name(target: Dictionary) -> String:
	var full: String = String(target.get("name", ""))
	if full.begins_with("refs/"):
		return full
	var short: String = String(target.get("short", ""))
	match String(target.get("type", "")):
		"branch":
			return "refs/heads/" + short
		"remote":
			return "refs/remotes/" + short
		"tag":
			return "refs/tags/" + short
	return ""


## Puts text on the clipboard; tests replace it to record what was copied.
static var clipboard: Callable = func(text: String) -> void: DisplayServer.clipboard_set(text)


## Puts `text` on the clipboard and says so.
func _copy(text: String) -> void:
	clipboard.call(text)
	_feedback.toasts.show_success(tr("Copied"))


## Merge workflows (UX.md): merging into the current branch, the operation
## banner, the conflict resolver and the undo strip.
func _register_merge_actions() -> void:
	var page: Callable = func() -> RepoTab: return current_page()
	var is_ready: Callable = func() -> bool:
		return page.call() != null and page.call().session != null and page.call().session.is_ready()
	var session: Callable = func() -> RepoSession: return page.call().session
	var ops: Callable = func() -> RepoOps: return page.call().ops()
	var changes: Callable = func() -> ChangesView: return page.call().changes()
	var idle: Callable = func() -> bool: return is_ready.call() and session.call().operation().is_empty()
	var has_head: Callable = func() -> bool:
		return idle.call() and not String(session.call().status().get("oid", "")).is_empty()
	var ref: Callable = func() -> Dictionary: return page.call().ref_target() if is_ready.call() else {}
	Actions.register(&"branch.merge", "Merge / Rebase…", "Branches",
			func() -> void:
				var target: Dictionary = ref.call()
				if target.is_empty():
					current_view().open_merge_picker()
				else:
					ops.call().merge_into_current(String(target["name"]), String(target["short"])),
			PackedStringArray(["Ctrl+Shift+B"]),
			func() -> bool:
				var target: Dictionary = ref.call()
				return has_head.call() and (target.is_empty() or (String(target["type"]) in ["branch", "remote", "tag"]
						and not bool(target.get("is_head", false)))),
			func() -> String:
				if is_ready.call() and not idle.call():
					return "Finish the operation in progress first"
				if bool(ref.call().get("is_head", false)):
					return "Already checked out"
				return "No commits yet")
	Actions.register(&"commit.merge", "Merge / Rebase commit…", "History",
			func() -> void:
				var target: Dictionary = page.call().commit_target()
				ops.call().merge_into_current(String(target["hash"]), ShortHash.of(String(target["hash"]))),
			PackedStringArray(),
			func() -> bool:
				var target: Dictionary = page.call().commit_target() if is_ready.call() else {}
				return has_head.call() and not target.is_empty() and not bool(target.get("in_head", true)),
			func() -> String:
				var why: String = _repo_block()
				if not why.is_empty():
					return why
				if not idle.call():
					return "Finish the operation in progress first"
				if not has_head.call():
					return "No commits yet"
				if page.call().commit_target().is_empty():
					return "Select a commit in History"
				return "Already in the current branch")
	var operation: Callable = func() -> String: return session.call().operation() if is_ready.call() else ""
	var conflicts: Callable = func() -> int:
		return int(session.call().operation_info().get("conflicts", 0)) if is_ready.call() else 0
	Actions.register(&"operation.continue", "Continue the operation in progress", "Repository",
			func() -> void: current_view().continue_operation(), PackedStringArray(),
			func() -> bool: return not String(operation.call()).is_empty() and String(operation.call()) != "bisect" \
					and int(conflicts.call()) == 0,
			func() -> String:
				return "Resolve conflicts first" if int(conflicts.call()) > 0 else "Nothing in progress")
	Actions.register(&"operation.skip", "Skip this commit", "Repository",
			func() -> void: ops.call().skip_operation(), PackedStringArray(),
			func() -> bool: return String(operation.call()) in ["rebase", "am"], _says("Nothing to skip"))
	Actions.register(&"operation.open_resolver", "Open the conflict resolver", "Repository",
			func() -> void: current_view().open_resolver(), PackedStringArray(),
			func() -> bool: return int(conflicts.call()) > 0, _says("No conflicts"))
	# The resolver: the block at the diff's cursor, else the first one.
	var blocks: Callable = func() -> bool:
		return is_ready.call() and page.call().view == WorktreeView.View.CHANGES and changes.call().has_conflict_blocks()
	var no_blocks: Callable = _says("Select a conflicted file")
	for entry: Array in [[&"conflict.use_ours", "Use ours for this conflict", "ours", "Alt+O"],
			[&"conflict.use_theirs", "Use theirs for this conflict", "theirs", "Alt+T"],
			[&"conflict.use_both", "Use both (ours, then theirs)", "ours_theirs", "Alt+B"],
			[&"conflict.use_both_reversed", "Use both (theirs, then ours)", "theirs_ours", "Alt+Shift+B"]]:
		var choice: String = entry[2]
		Actions.register(entry[0], entry[1], "Conflicts",
				func() -> void: changes.call().resolve_block(changes.call().current_block(), choice),
				PackedStringArray([entry[3]]), blocks, no_blocks)
	# F8 in All files mode crosses into the other conflicted cards.
	var steps: Callable = func() -> bool:
		return is_ready.call() and page.call().view == WorktreeView.View.CHANGES and changes.call().can_step_conflict()
	Actions.register(&"conflict.next", "Next conflict", "Conflicts",
			func() -> void: changes.call().step_conflict(true), PackedStringArray(["F8"]), steps, no_blocks)
	Actions.register(&"conflict.previous", "Previous conflict", "Conflicts",
			func() -> void: changes.call().step_conflict(false), PackedStringArray(["Shift+F8"]), steps, no_blocks)
	# Choices write the file: its unsaved edits are saved first (UnsavedEdits).
	var saved_first: Callable = func(action: Callable, path: String) -> void:
		changes.call().unsaved().before_action(action, PackedStringArray([path]))
	Actions.register(&"conflict.undo", "Undo last conflict choice", "Conflicts",
			func() -> void:
				saved_first.call(func() -> void: changes.call().undo_block_choice(), session.call().last_block_choice_path()),
			PackedStringArray(),
			func() -> bool: return is_ready.call() and session.call().can_undo_block_choice(),
			_says("No conflict choice to undo"))
	# Whole files, from the changed files' menu.
	var row: Callable = func() -> Dictionary:
		if not is_ready.call() or page.call().view != WorktreeView.View.CHANGES:
			return {}
		var list: ChangeList = changes.call().list()
		return list.row(list.cursor)
	for entry: Array in [[&"conflict.file_ours", "Use ours for file", "ours"],
			[&"conflict.file_theirs", "Use theirs for file", "theirs"]]:
		var choice: String = entry[2]
		Actions.register(entry[0], entry[1], "Conflicts",
				func() -> void:
					var path: String = String(row.call()["path"])
					saved_first.call(func() -> void: ops.call().resolve_file(path, choice), path),
				PackedStringArray(),
				func() -> bool: return bool(row.call().get("conflicted", false)), no_blocks)
		Actions.set_visible(entry[0], func() -> bool: return bool(row.call().get("conflicted", false)))
	Actions.register(&"conflict.reopen", "Reopen conflicts…", "Conflicts",
			func() -> void:
				var path: String = String(row.call()["path"])
				saved_first.call(func() -> void: ops.call().reopen_conflicts(path), path),
			PackedStringArray(),
			func() -> bool: return bool(row.call().get("resolved", false)), _says("Select a resolved file"))
	Actions.set_visible(&"conflict.reopen", func() -> bool: return bool(row.call().get("resolved", false)))
	Actions.register(&"commit.undo", "Undo last commit", "Changes",
			func() -> void: ops.call().undo_commit(), PackedStringArray(),
			func() -> bool: return is_ready.call() and not session.call().undoable_commit().is_empty(),
			_says("No unpushed commit"))
	# The undo strip's Compare: the branch before and after a rebase or
	# history edit made here, commit by commit.
	var rewritten: Callable = func() -> bool:
		return is_ready.call() and not String(session.call().undoable_commit().get("versions_before", "")).is_empty()
	Actions.register(&"commit.compare_versions", "Compare before and after", "Changes",
			func() -> void:
				var undo: Dictionary = session.call().undoable_commit()
				var branch: String = session.call().current_branch()
				current_view().open_compare(String(undo["versions_before"]),
						branch if not branch.is_empty() else String(undo["versions_after"]), false, "versions"),
			PackedStringArray(), rewritten, _says("Nothing rebased or edited here"))
	# The undo strip's Delete: the branch the unpushed merge into the default
	# branch brought in, with its worktree (see `RepoOps.delete_merged`).
	Actions.register(&"branch.delete_merged", "Delete merged branch…", "Branches",
			func() -> void: ops.call().delete_merged(String(session.call().merged_branch()["branch"])),
			PackedStringArray(),
			func() -> bool: return is_ready.call() and not session.call().merged_branch().is_empty(),
			_says("Nothing merged into the default branch here"))
	_register_edit_undo(is_ready, session)


## Edit → Undo (Ctrl+Z): takes back the newest file-level change, a
## discard, an ignore rule, a shelf discard or a conflict choice, whichever
## came last (core keeps the order). Undo last commit stays apart.
func _register_edit_undo(is_ready: Callable, session: Callable) -> void:
	# A move of one of the repository's worktrees, undone from whichever is shown.
	Actions.register(&"worktree.undo_move", "Undo move", "Worktrees",
			func() -> void: current_page().ops().undo_worktree_move(), PackedStringArray(),
			func() -> bool: return is_ready.call() and not session.call().newest_worktree_move().is_empty(),
			_says("No moved worktree"))
	# What Clean up deleted, but for its worktrees' folders.
	Actions.register(&"repo.undo_clean_up", "Undo clean up", "Repository",
			func() -> void: current_page().ops().undo_clean_up(), PackedStringArray(),
			func() -> bool: return is_ready.call() and session.call().newest_undo() == "cleanup",
			_says("Nothing to undo"))
	# A landed worktree, but for its folder.
	Actions.register(&"worktree.undo_land", "Undo land", "Worktrees",
			func() -> void: current_page().ops().undo_land(), PackedStringArray(),
			func() -> bool: return is_ready.call() and session.call().newest_undo() == "land",
			_says("Nothing to undo"))
	# A replace in Search's files, undone from any view.
	Actions.register(&"search.undo_replace", "Undo replace in files", "Search",
			func() -> void: current_view().search().undo_replace(), PackedStringArray(),
			func() -> bool: return is_ready.call() and session.call().newest_undo() == "search_replace",
			_says("No replace to undo"))
	# Overwrite, Recreate or Discard on a file opened from an SSH host.
	Actions.register(&"changes.undo_host_file", "Undo choice about an opened file", "Changes",
			func() -> void: session.call().undo_host_copy(), PackedStringArray(),
			func() -> bool: return is_ready.call() and session.call().newest_undo() == "host_copy",
			_says("Nothing to undo"))
	var kinds: Dictionary[String, StringName] = {
		"host_copy": &"changes.undo_host_file",
		"discard": &"changes.undo_discard", "apply_patch": &"changes.undo_discard",
		"ignore_rule": &"changes.undo_ignore",
		"shelf_discard": &"shelf.undo_discard", "conflict_choice": &"conflict.undo",
		"save": &"changes.undo_save", "worktree_move": &"worktree.undo_move",
		"search_replace": &"search.undo_replace", "delete_group": &"changes.undo_delete_group",
		"cleanup": &"repo.undo_clean_up", "land": &"worktree.undo_land"}
	var labels: Dictionary[String, String] = {
		"overwrite": "Undo overwrite", "recreate": "Undo recreate",
		"discard": "Undo discard", "apply_patch": "Undo apply patch",
		"ignore_rule": "Undo ignore rule", "save": "Undo save",
		"shelf_discard": "Undo shelf discard", "conflict_choice": "Undo conflict choice",
		"hide": "Undo hide edits", "show": "Undo show edits", "worktree_move": "Undo move worktree",
		"search_replace": "Undo replace in files", "delete_group": "Undo delete group",
		"cleanup": "Undo clean up", "land": "Undo land"}
	var newest: Callable = func() -> String:
		return String(session.call().newest_undo()) if is_ready.call() else ""
	# The ignore stack also holds hidden and shown edits: name what Undo takes back.
	var label_of: Callable = func() -> String:
		var kind: String = newest.call()
		if kind == "host_copy":
			kind = String(session.call().host_copy_undo_kind())
		if kind == "ignore_rule":
			var flagged: String = String(session.call().ignore_undo_kind())
			if flagged in ["hide", "show"]:
				kind = flagged
		return labels.get(kind, "")
	var undo: ActionRegistry.Action = Actions.register(&"edit.undo", "Undo", "Edit",
			func() -> void: Actions.get_action(kinds[newest.call()]).run.call(),
			PackedStringArray(["Ctrl+Z"]),
			func() -> bool: return kinds.has(newest.call()),
			_says("Nothing to undo"))
	undo.dynamic_label = label_of
	Actions.get_action(&"changes.undo_ignore").dynamic_label = func() -> String:
		var flagged: String = String(session.call().ignore_undo_kind()) if is_ready.call() else ""
		return labels.get(flagged, "") if flagged in ["hide", "show"] else ""
	# Each kind's own action shows Ctrl+Z while it is the one Undo takes back.
	for kind: String in kinds:
		var kind_name: String = kind
		Actions.get_action(kinds[kind]).shortcut_from = func() -> StringName:
			return &"edit.undo" if newest.call() == kind_name else &""


## Worktree actions: the new-task flow, and a chip's show, open, land, lock,
## move, locate and remove.
func _register_worktree_actions() -> void:
	var is_ready: Callable = func() -> bool:
		var page: RepoTab = current_page()
		return page != null and page.session != null and page.session.is_ready()
	var ops: Callable = func() -> RepoOps: return current_page().ops()
	# The menu's worktree, else (the menu bar, the palette) the selected one.
	var worktree: Callable = func() -> Dictionary:
		if not is_ready.call():
			return {}
		var target: Dictionary = current_page().ref_target()
		if target.is_empty():
			return current_page().current_worktree_ref()
		return target if String(target.get("type", "")) == "worktree" else {}
	var openable: Callable = func() -> bool:
		var wt: Dictionary = worktree.call()
		return not wt.is_empty() and not bool(wt["prunable"])
	var no_main: Callable = func() -> String: return _or(_repo_block(), "Loading worktrees")
	Actions.register(&"task.new", "New worktree…", "Worktrees",
			func() -> void: ops.call().new_worktree(), PackedStringArray(["Ctrl+T"]),
			func() -> bool: return is_ready.call() and not current_page().session.main_worktree().is_empty(), no_main)
	Actions.register(&"worktree.setup", "Worktree setup…", "Worktrees",
			func() -> void: ops.call().edit_worktree_setup(), PackedStringArray(),
			func() -> bool: return is_ready.call() and not current_page().session.main_worktree().is_empty(), no_main)
	# Why the menu's worktree cannot be opened: none, or its folder is gone.
	var not_openable: Callable = func() -> String:
		var wt: Dictionary = worktree.call()
		if wt.is_empty():
			return _or(_repo_block(), "Select a worktree")
		return "Worktree folder is missing" if bool(wt["prunable"]) else ""
	Actions.register(&"worktree.open", "Show worktree", "Worktrees",
			func() -> void: current_page().show_worktree(String(worktree.call()["path"])), PackedStringArray(),
			func() -> bool: return openable.call() and not bool(worktree.call()["is_head"]),
			func() -> String: return _or(String(not_openable.call()), "Already shown"))
	Actions.register(&"worktree.open_terminal", "Open terminal", "Worktrees",
			func() -> void: ops.call().open_terminal(String(worktree.call()["path"])), PackedStringArray(),
			openable, not_openable)
	Actions.register(&"worktree.show_in_file_manager", "Show in file manager", "Worktrees",
			func() -> void: ops.call().show_in_file_manager(String(worktree.call()["path"])), PackedStringArray(),
			openable, not_openable)
	Actions.register(&"worktree.copy_path", "Copy path", "Worktrees",
			func() -> void: DisplayServer.clipboard_set(String(worktree.call()["path"])), PackedStringArray(),
			func() -> bool: return not worktree.call().is_empty(),
			func() -> String: return _or(_repo_block(), "Select a worktree"))
	Actions.register(&"worktree.lock", "Lock…", "Worktrees",
			func() -> void: ops.call().lock_worktree(String(worktree.call()["path"])), PackedStringArray(),
			func() -> bool:
				var wt: Dictionary = worktree.call()
				return not wt.is_empty() and not bool(wt["is_main"]) and not bool(wt["locked"]),
			func() -> String:
				var wt: Dictionary = worktree.call()
				if wt.is_empty():
					return _or(_repo_block(), "Select a worktree")
				return "The main worktree can't be locked" if bool(wt["is_main"]) else "Already locked")
	Actions.register(&"worktree.unlock", "Unlock", "Worktrees",
			func() -> void: ops.call().unlock_worktree(String(worktree.call()["path"])), PackedStringArray(),
			func() -> bool: return bool(worktree.call().get("locked", false)),
			func() -> String: return _or(_repo_block(), "Not locked"))
	var land_block: Callable = func() -> String:
		var wt: Dictionary = worktree.call()
		return String(current_page().session.land_info(String(wt["path"])).get("block", "")) if not wt.is_empty() else "none"
	Actions.register(&"worktree.land", "Land…", "Worktrees",
			func() -> void: ops.call().land_worktree(String(worktree.call()["path"])), PackedStringArray(),
			func() -> bool: return String(land_block.call()).is_empty(),
			func() -> String:
				if bool(worktree.call().get("is_main", false)):
					return "The main worktree can't land"
				return LAND_BLOCKS.get(land_block.call(), _or(_repo_block(), "Select a worktree")))
	# A missing worktree's Delete… forgets it (its folder is already gone).
	Actions.register(&"worktree.remove", "Delete…", "Worktrees",
			func() -> void: ops.call().remove_worktree(worktree.call()), PackedStringArray(),
			func() -> bool:
				var wt: Dictionary = worktree.call()
				return not wt.is_empty() and not bool(wt["is_main"]),
			func() -> String:
				if worktree.call().is_empty():
					return _or(_repo_block(), "Select a worktree")
				return "The main worktree can't be deleted")
	Actions.register(&"worktree.move", "Move…", "Worktrees",
			func() -> void: ops.call().move_worktree(worktree.call()), PackedStringArray(),
			func() -> bool:
				var wt: Dictionary = worktree.call()
				return openable.call() and not bool(wt["is_main"]) and not bool(wt["locked"]),
			func() -> String:
				var why: String = String(not_openable.call())
				if why == "Worktree folder is missing":
					return "Worktree folder is missing (Locate…)"
				if not why.is_empty():
					return why
				if bool(worktree.call()["is_main"]):
					return "The main worktree can't be moved"
				return "Locked: unlock it first")
	Actions.register(&"worktree.locate", "Locate…", "Worktrees",
			func() -> void: ops.call().locate_worktree(worktree.call()), PackedStringArray(),
			func() -> bool:
				return bool(worktree.call().get("prunable", false)) and not bool(worktree.call().get("unlisted", false)),
			func() -> String: return _or(_repo_block(), "Worktree folder is not missing"))
	var is_pinned: Callable = func() -> bool:
		var wt: Dictionary = worktree.call()
		return not wt.is_empty() and current_page().strip().is_pinned(String(wt["path"]))
	Actions.register(&"worktree.pin", "Pin", "Worktrees",
			func() -> void: current_page().strip().set_pinned(String(worktree.call()["path"]), true), PackedStringArray(),
			func() -> bool: return not worktree.call().is_empty() and not is_pinned.call(),
			func() -> String: return _or(_repo_block(), "Already pinned"))
	Actions.register(&"worktree.unpin", "Unpin", "Worktrees",
			func() -> void: current_page().strip().set_pinned(String(worktree.call()["path"]), false), PackedStringArray(),
			func() -> bool: return is_pinned.call() and not bool(worktree.call()["is_main"]),
			func() -> String:
				if bool(worktree.call().get("is_main", false)):
					return "The main worktree is always pinned"
				return _or(_repo_block(), "Not pinned"))
	# The main worktree cannot be locked, moved or deleted; Lock and Unlock
	# show by turns, and Locate… takes Move…'s place while the folder is missing.
	var not_main: Callable = func() -> bool: return not bool(worktree.call().get("is_main", false))
	Actions.set_visible(&"worktree.remove", not_main)
	Actions.set_visible(&"worktree.land", not_main)
	Actions.set_visible(&"worktree.move", func() -> bool:
		return not_main.call() and not bool(worktree.call().get("prunable", false)))
	Actions.set_visible(&"worktree.locate", func() -> bool:
		return bool(worktree.call().get("prunable", false)) and not bool(worktree.call().get("unlisted", false)))
	Actions.set_visible(&"worktree.pin", func() -> bool: return not_main.call() and not is_pinned.call())
	Actions.set_visible(&"worktree.unpin", func() -> bool: return not_main.call() and is_pinned.call())
	Actions.set_visible(&"worktree.lock", func() -> bool:
		return not_main.call() and not bool(worktree.call().get("locked", false)))
	Actions.set_visible(&"worktree.unlock", func() -> bool: return bool(worktree.call().get("locked", false)))


func _update_localized_actions() -> void:
	for i: int in CHIP_SHORTCUTS:
		Actions.get_action(StringName("worktree.select_%d" % (i + 1))).label = tr("Show worktree %d") % (i + 1)
	for i: int in VIEW_SHORTCUTS:
		Actions.get_action(StringName("view.select_%d" % (i + 1))).label = tr("Show view %d") % (i + 1)
	for choice: String in ["system", "light", "dark"]:
		Actions.get_action(StringName("view.theme_" + choice)).label = tr("Theme: %s") % tr(choice.capitalize())


func _open_settings() -> void:
	settings_window().open()


func settings_window() -> Variant:
	return _later(&"settings")


## Where a new branch or tag starts: `[commit-ish, label]` from the menu's
## ref, the history's commit, or HEAD. The history always has a commit
## selected, so HEAD's own commit counts as HEAD (local changes come along).
func _start_point(ref: Dictionary, commit: Dictionary) -> Array:
	if not ref.is_empty():
		return [String(ref["name"]), String(ref["short"])]
	var head_oid: String = String(current_page().session.status().get("oid", ""))
	if not commit.is_empty() and String(commit["hash"]) != head_oid:
		var oid: String = String(commit["hash"])
		return [oid, "%s “%s”" % [ShortHash.of(oid), String(commit["subject"])]]
	var head: String = current_page().session.current_branch()
	return ["HEAD", head if not head.is_empty() else "HEAD"]


## The text of a toast about `error` in `repo_path` (`Toasts.message_provider`):
## git's, unless files whose edits are hidden are what is in the way, or a
## remote could not be reached, found or signed in to.
func _error_message(repo_path: String, error: Dictionary, message: String) -> String:
	var host: String = String(error.get("host", ""))
	match String(error.get("kind", "")):
		# Locate…'s refusals are the core's own sentences.
		"wrong_worktree":
			return tr(message)
		"offline":
			return L10n.remote_error(error)
		"auth_failed":
			# An auto-fetch never asks: it says where to sign in.
			if String(error.get("job", "")) == "auto-fetch":
				return tr("Sign in to %s") % host if not host.is_empty() else tr("Sign in to the remote")
			return L10n.remote_error(error)
		"non_fast_forward":
			if String(error.get("command", "")).begins_with("push"):
				return tr("The remote has new commits")
		"remote_not_found":
			var remote: String = _command_remote(repo_path, String(error.get("command", "")))
			if not remote.is_empty():
				return tr("Check the URL of %s, or that you have access") % remote
	if String(error.get("kind", "")) != "local_changes":
		return message
	var page: RepoTab = page_for(repo_path)
	var view: WorktreeView = page.view_for(repo_path) if page != null else null
	if view == null or view.session == null:
		return message
	var blocking: PackedStringArray = view.session.edits_hidden_in(String(error.get("stderr", "")))
	if blocking.is_empty():
		return message
	if blocking.size() == 1:
		return tr("Your hidden edits to %s are in the way") % blocking[0].get_file()
	return tr("Your hidden edits to %d files are in the way") % blocking.size()


## Buttons for a toast about `error` in `repo_path` (`Toasts.fix_provider`).
func _error_fixes(repo_path: String, error: Dictionary) -> Array[Dictionary]:
	var fixes: Array[Dictionary] = []
	var page: RepoTab = page_for(repo_path)
	if page == null:
		return fixes
	var view: WorktreeView = page.view_for(repo_path)
	if view == null:
		return fixes
	var ops: RepoOps = view.ops()
	var command: String = String(error.get("command", ""))
	match String(error.get("kind", "")):
		"local_changes":
			# Files whose edits are hidden are in the way, though Changes shows none.
			var blocking: PackedStringArray = view.session.edits_hidden_in(String(error.get("stderr", "")))
			if not blocking.is_empty():
				fixes.append({"label": "Show edits again", "run": func() -> void:
					view.changes().ignore_ops().show_edits(blocking)})
		"non_fast_forward":
			# Only a push of the current branch: pulling pulls that one.
			var branch: String = view.session.current_branch()
			if command.begins_with("push ") and not branch.is_empty() \
					and command.contains("refs/heads/%s:" % branch):
				fixes.assign(ops.diverged_fixes())
		"offline":
			var again: Callable = _sync_retry(ops, command, view.session.current_branch())
			if again.is_valid():
				fixes.append({"label": "Try again", "run": again})
		"remote_not_found":
			var remote: String = _command_remote(repo_path, command)
			if remote in view.session.remotes():
				fixes.append({"label": "Change URL…", "run": func() -> void: ops.edit_remote_url(remote)})
		"auth_failed":
			# Try again asks again (an auto-fetch's runs a Fetch you start,
			# which may ask); in a terminal the credential helper or ssh-agent
			# can sign in too.
			var retry: Callable = (func() -> void: ops.fetch()) if String(error.get("job", "")) == "auto-fetch" \
					else _sync_retry(ops, command, view.session.current_branch())
			if retry.is_valid():
				fixes.append({"label": "Try again", "run": retry})
			var args: PackedStringArray = PackedStringArray(["git"])
			for arg: String in command.split(" ", false):
				if arg != "--progress":
					args.append(arg)
			var line: String = " ".join(args)
			fixes.append({"label": "Open terminal", "run": func() -> void:
				DisplayServer.clipboard_set(line)
				ops.open_terminal()
				_toasts.show_success(tr("Copied %s") % line)})
		"diverged":
			fixes.append({"label": "Pull and merge", "run": func() -> void: ops.pull("merge")})
			fixes.append({"label": "Pull and rebase", "run": func() -> void: ops.pull("rebase")})
		"conflict":
			if command.begins_with("pull"):
				fixes.append({"label": "Abort", "run": func() -> void:
					ops.when_clear("worktree", PackedStringArray(), view.session.abort_operation)})
		"checked_out_elsewhere":
			var stderr: String = String(error.get("stderr", ""))
			var at: int = stderr.find(" at '")
			if at >= 0:
				var path: String = stderr.substr(at + 5).get_slice("'", 0)
				fixes.append({"label": "Show that worktree", "run": func() -> void: open_repo(path)})
		"in_use", "folder_left":
			if not RepoOps.removed_worktree(error).is_empty():
				fixes.append({"label": "Try again", "run": func() -> void: ops.retry_worktree_delete(error)})
			elif not RepoOps.moved_worktree(error).is_empty():
				fixes.append({"label": "Try again", "run": func() -> void: ops.retry_worktree_move(error)})
	# A fetch of one remote (Add… fetches the new one): its URL may be wrong.
	var fetched: String = command.get_slice(" ", command.get_slice_count(" ") - 1)
	if command.begins_with("fetch ") and fetched in view.session.remotes() \
			and not fixes.any(func(fix: Dictionary) -> bool: return fix["label"] == "Change URL…"):
		fixes.append({"label": "Change URL…", "run": func() -> void: ops.edit_remote_url(fetched)})
	return fixes


## The remote a fetch, pull or push `command` talked to: the one it names,
## else the repository's default remote; "" for other commands.
func _command_remote(repo_path: String, command: String) -> String:
	var args: PackedStringArray = command.split(" ", false)
	if args.is_empty() or not args[0] in ["fetch", "pull", "push"]:
		return ""
	var dashes: int = args.find("--")
	if dashes >= 0 and dashes + 1 < args.size():
		return args[dashes + 1]
	for i: int in range(1, args.size()):
		if not args[i].begins_with("-"):
			return args[i]
	var page: RepoTab = page_for(repo_path)
	var view: WorktreeView = page.view_for(repo_path) if page != null else null
	return view.session.default_remote() if view != null else ""


## Runs fetch, pull or push `command` again, as Sync would; invalid for
## other commands, and for a push of anything but `branch` (a tag's, say).
func _sync_retry(ops: RepoOps, command: String, branch: String) -> Callable:
	if command.begins_with("fetch "):
		return func() -> void: ops.fetch()
	if command.begins_with("pull "):
		return func() -> void: ops.pull()
	if command.begins_with("push ") and not branch.is_empty() and command.contains("refs/heads/%s:" % branch):
		return func() -> void: ops.push()
	return Callable()


## Errors a dialog follows up need no toast (`Toasts.error_filter`).
func _error_handled_elsewhere(repo_path: String, error: Dictionary) -> bool:
	var page: RepoTab = page_for(repo_path)
	var view: WorktreeView = page.view_for(repo_path) if page != null else null
	return view != null and view.ops().handles_error(error)


## The diff with keyboard focus, or null.
func _focused_diff() -> DiffView:
	return get_viewport().gui_get_focus_owner() as DiffView


## The stream of cards on screen in All files mode (History's, Compare's
## or a shelf's), else null: find and the change jumps go across its files.
func _all_files_stream() -> DiffStream:
	var page: RepoTab = current_page()
	if page == null or page.session == null:
		return null
	match page.view:
		WorktreeView.View.HISTORY:
			if page.history().details().all_files():
				return page.history().details().stream()
		WorktreeView.View.COMPARE:
			var compare: CompareView = page.active_view().compare()
			if compare.all_files() and compare.has_comparison():
				return compare.stream()
		WorktreeView.View.SHELVES:
			if page.changes().shows_shelf_stream() and not page.changes().selected_shelf().is_empty():
				return page.changes().shelf_stream()
		WorktreeView.View.CHANGES:
			if page.changes().shows_changes_stream():
				return page.changes().changes_stream()
	return null


## Whether the diff actions may act on `panel`: any panel but a card of All
## files mode other than its stream's focused card.
static func _acts_on(panel: DiffPanel) -> bool:
	if panel == null or not panel.is_card:
		return panel != null
	var stream: DiffStream = panel.get_parent() as DiffStream
	return stream != null and stream.focused_panel() == panel


## Whether `node` is inside a card of All files mode.
static func _in_card(node: Node) -> bool:
	while node != null:
		if node is DiffPanel:
			return (node as DiffPanel).is_card
		node = node.get_parent()
	return false


## The find bar Ctrl+F opens: the focused diff's (or blame's; a card's is
## its stream's, across files), or the one whose field has the focus; null
## when the focus is elsewhere.
func _focused_find() -> DiffFind:
	var focus: Control = get_viewport().gui_get_focus_owner()
	if _in_card(focus):
		var up: Node = focus
		while up != null and not up is DiffStream:
			up = up.get_parent()
		return (up as DiffStream).find_bar() if up != null else null
	var diff: DiffView = focus as DiffView
	if diff != null:
		return diff.find
	var node: Node = focus
	while node != null:
		if node is DiffFind:
			return node as DiffFind
		node = node.get_parent()
	return null


## A find bar open on screen (the focused one first), or null.
func _open_find() -> DiffFind:
	var focused: DiffFind = _focused_find()
	if focused != null and focused.is_open() and focused.is_visible_in_tree():
		return focused
	for node: Node in get_tree().get_nodes_in_group(DiffFind.GROUP):
		var find: DiffFind = node as DiffFind
		if find.is_open() and find.is_visible_in_tree() and not _in_card(find):
			return find
	return null


## The find bar Replace in file opens: the one Find in file opens, when its
## file can be typed in; null otherwise.
func _replace_find() -> DiffFind:
	var find: DiffFind = _shown_find()
	return find if find != null and find.can_replace() else null


## Whether the focus is in a find bar's replace field, where Ctrl+Alt+Enter
## is Replace all rather than Absorb.
func _in_replace_field() -> bool:
	var find: DiffFind = _focused_find()
	return find != null and find.is_replacing() \
			and find.replace_field().text_box() == get_viewport().gui_get_focus_owner()


## The find bar Find in file opens: the focused one, an open one, else the
## first on screen with text to find in; null for none.
func _shown_find() -> DiffFind:
	var focused: DiffFind = _focused_find()
	if focused != null and focused.can_open():
		return focused
	var open: DiffFind = _open_find()
	if open != null:
		return open
	for node: Node in get_tree().get_nodes_in_group(DiffFind.GROUP):
		var find: DiffFind = node as DiffFind
		if find.can_open() and not _in_card(find):
			return find
	return null


## The diff that the next and previous change move in: the focused one,
## else the one on screen; null when it has no rows or no changes source.
func _navigable_diff() -> DiffView:
	var diff: DiffView = _focused_diff()
	var view: WorktreeView = current_view()
	if diff == null and view != null and view.view == WorktreeView.View.FILE:
		diff = view.file_view().blame_view()
	if diff == null:
		for node: Node in get_tree().get_nodes_in_group(DiffPanel.GROUP):
			var panel: DiffPanel = node as DiffPanel
			if _acts_on(panel) and panel.is_visible_in_tree() and panel.view().row_count() > 0:
				diff = panel.view()
				break
	return diff if diff != null and diff.row_count() > 0 and diff.has_changes() else null


## The diff whose caret or selection is on a moved line (the other end
## of a move is a Ctrl+F7 away), or null.
func _moved_diff() -> DiffView:
	var diff: DiffView = _focused_diff()
	var stream: DiffStream = _all_files_stream()
	if diff == null and stream != null and stream.focused_panel() != null:
		diff = stream.focused_panel().view()
	if diff == null:
		diff = _navigable_diff()
	return diff if diff != null and diff.moved_at_selection().x >= 0 else null


## Moves to the next or previous change of the Markdown preview on screen,
## else of the navigable diff.
func _jump_to_change(forward: bool) -> void:
	var stream: DiffStream = _all_files_stream()
	if stream != null:
		stream.step_change(forward)
		return
	var panel: DiffPanel = _preview_panel()
	if panel != null:
		panel.markdown_view().jump_to_change(forward)
	elif _navigable_diff() != null:
		_navigable_diff().jump_to_change(forward)


## The diff panel on screen showing a Markdown preview with changes, or null
## (a focused diff elsewhere wins).
func _preview_panel() -> DiffPanel:
	if _focused_diff() != null:
		return null
	for node: Node in get_tree().get_nodes_in_group(DiffPanel.GROUP):
		var panel: DiffPanel = node as DiffPanel
		if _acts_on(panel) and panel.can_jump_in_preview():
			return panel
	return null


## The diff panel on screen that can show its whole file, or null.
func _shown_diff_panel() -> DiffPanel:
	for node: Node in get_tree().get_nodes_in_group(DiffPanel.GROUP):
		var panel: DiffPanel = node as DiffPanel
		if _acts_on(panel) and panel.can_toggle_whole_file():
			return panel
	return null


## The diff panel whose mode the cycle shortcut changes: the focused diff's,
## else the first on screen; null when it offers fewer than two modes.
func _mode_diff_panel() -> DiffPanel:
	var focused: DiffView = _focused_diff()
	var panels: Array[Node] = get_tree().get_nodes_in_group(DiffPanel.GROUP)
	if focused != null:
		for node: Node in panels:
			var panel: DiffPanel = node as DiffPanel
			if panel != null and panel.view() == focused:
				return panel if panel.can_cycle_mode() else null
	for node: Node in panels:
		var panel: DiffPanel = node as DiffPanel
		if _acts_on(panel) and panel.can_cycle_mode():
			return panel
	return null


## The open action of the current view: Search's, or the diff's.
func _open_action() -> StringName:
	var page: RepoTab = current_page()
	return &"search.open_file" if page != null and page.view == WorktreeView.View.SEARCH else &"diff.open_file"


## Why action `id` can't run on the current tab's SSH host, or "" (the
## action decides): see `SSH_LOCAL_ONLY` and `SSH_HOST_FAMILIES`.
func _ssh_gate(id: StringName) -> String:
	var page: RepoTab = current_page()
	if page == null or not page.is_ssh():
		return ""
	if id in SSH_LOCAL_ONLY:
		return tr("On an SSH host")
	var host: String = page.disconnected_host()
	if host.is_empty():
		return ""
	var text: String = String(id)
	# Past the family: "definition" holds "init".
	var verb: String = text.substr(text.find(".") + 1)
	for family: String in SSH_HOST_FAMILIES:
		if text.begins_with(family):
			for word: String in SSH_OFFLINE_WORDS:
				if verb.contains(word):
					return ""
			return tr("Disconnected from %s") % host
	return ""


## Opens the file the open action `open` opens with `how` (`OpenWith.launcher`):
## Search's file or the definition's as it is on disk, else the version the diff shows.
func _open_with(open: StringName, how: Dictionary) -> void:
	var page: RepoTab = current_page()
	if page == null or page.session == null:
		return
	if open == &"search.open_file":
		OpenWith.open_path(current_view().search().target_absolute(), how)
	elif open == &"definition.open_file":
		OpenWith.open_path(current_view().definition_absolute(), how)
	else:
		page.ops().open_version_with(_diff_slot(page), how)


## The file the current view shows (worktree-relative): its diff's, or
## File history's version; "" for none (Open, Copy file path).
func _open_path() -> String:
	var page: RepoTab = current_page()
	if page == null or page.session == null or not page.session.is_ready():
		return ""
	if page.view == WorktreeView.View.SEARCH:
		return ""
	if page.view == WorktreeView.View.FILE:
		return page.active_view().file_view().version_path()
	if page.view == WorktreeView.View.FILES:
		return page.active_view().files_view().current_path()
	var panel: DiffPanel = _view_diff_panel(page)
	return panel.shown_path() if panel != null else ""


## `_open_path()`'s file in the working copy (absolute; it may be missing),
## or "".
func _open_file_on_disk() -> String:
	var path: String = _open_path()
	return current_page().session.toplevel().path_join(path) if not path.is_empty() else ""


## Whether Files shows another version than the working copy: its files are
## not the ones on disk.
func _shows_other_version() -> bool:
	var view: WorktreeView = current_view()
	return view != null and view.view == WorktreeView.View.FILES and not view.files_view().is_working()


## The files Fold file… adds a pattern for: the highlighted files of the
## current view's file list (Changes, the commit's files or Compare's), none
## while one is conflicted or ignored; the files of the folder a menu opened
## on.
func fold_paths() -> PackedStringArray:
	if FolderTarget.is_set():
		return FolderTarget.files
	var page: RepoTab = current_page()
	if page == null or page.session == null:
		return PackedStringArray()
	match page.view:
		WorktreeView.View.CHANGES:
			return page.changes().ignore_paths()
		WorktreeView.View.HISTORY:
			return _list_paths(page.history().details().files())
		WorktreeView.View.COMPARE:
			return _list_paths(page.active_view().compare().file_list())
	return PackedStringArray()


## The files of `list`'s highlighted rows (the cursor's when none are); a
## folder's files for a folder.
static func _list_paths(list: FoldingFileList) -> PackedStringArray:
	var rows: PackedInt32Array = list.selected_rows()
	if rows.is_empty() and list.cursor >= 0:
		rows = PackedInt32Array([list.cursor])
	for index: int in rows:
		if list.is_folder_row(index):
			return list.row_paths(rows)
	var out: PackedStringArray = PackedStringArray()
	for index: int in rows:
		var path: String = list.path_at(index)
		if not path.is_empty():
			out.append(path)
	return out


## The Folded files group whose header has the cursor in the current
## view's file list (Changes, the commit's files or Compare's), or "".
func folded_header() -> String:
	var page: RepoTab = current_page()
	if page == null or page.session == null:
		return ""
	var list: FoldingFileList = null
	match page.view:
		WorktreeView.View.CHANGES:
			list = page.changes().list()
		WorktreeView.View.HISTORY:
			list = page.history().details().files()
		WorktreeView.View.COMPARE:
			list = page.active_view().compare().file_list()
	return list.group_name(list.cursor) if list != null else ""


## The diff panel of `page`'s current view (Changes' for File history and
## Search, which have none; in History's All files mode the focused card,
## null on a group row).
func _view_diff_panel(page: RepoTab) -> DiffPanel:
	match page.view:
		WorktreeView.View.HISTORY:
			return page.history().details().shown_diff_panel()
		WorktreeView.View.COMPARE:
			return page.active_view().compare().shown_diff_panel()
		WorktreeView.View.SHELVES:
			return page.changes().shown_diff_panel()
		WorktreeView.View.FILES:
			return page.active_view().files_view().panel()
	return page.changes().diff_panel()


## The session's diff slot that `page`'s current view shows.
static func _diff_slot(page: RepoTab) -> String:
	match page.view:
		WorktreeView.View.HISTORY:
			return page.history().details().shown_slot()
		WorktreeView.View.COMPARE:
			return page.active_view().compare().shown_slot()
		WorktreeView.View.SHELVES:
			return page.changes().shown_slot()
		WorktreeView.View.FILE:
			return FileView.SLOT
		WorktreeView.View.FILES:
			return FilesView.SLOT
	return "changes"


## The image viewer on screen that the zoom actions act on, or null.
func _zoomable_images() -> ImageDiffView:
	for node: Node in get_tree().get_nodes_in_group(DiffPanel.GROUP):
		var panel: DiffPanel = node as DiffPanel
		var images: ImageDiffView = panel.zoomable_images() if _acts_on(panel) else null
		if images != null:
			return images
	return null


## Whether a zoom action has something to act on: an image or code.
func _can_zoom() -> bool:
	return _zoomable_images() != null or _shows_code()


## Zooms the image shown in (`step` 1) or out (-1), or to 100% (0); else
## steps or resets the code size.
func _zoom(step: int) -> void:
	var images: ImageDiffView = _zoomable_images()
	if images != null:
		match step:
			1:
				images.zoom_in()
			-1:
				images.zoom_out()
			_:
				images.actual_size()
		return
	if step == 0:
		ThemeManager.set_code_size(self, int(Core.size_limits()["code_default"]))
	else:
		ThemeManager.step_code_size(self, step)


## Whether code is shown for the zoom actions: a text diff or the Markdown
## preview the diff actions act on, or the focus in a diff (blame, Search's
## preview).
func _shows_code() -> bool:
	for node: Node in get_tree().get_nodes_in_group(DiffPanel.GROUP):
		var panel: DiffPanel = node as DiffPanel
		if _acts_on(panel) and panel.shows_code():
			return true
	var focus: Node = get_viewport().gui_get_focus_owner()
	while focus != null:
		if focus is DiffView:
			return (focus as DiffView).is_visible_in_tree() and (focus as DiffView).row_count() > 0
		if focus is MarkdownDiffView:
			return (focus as MarkdownDiffView).is_visible_in_tree()
		focus = focus.get_parent()
	return false


func _toggle_minimap() -> void:
	var value: bool = not Core.diff_minimap()
	Core.set_diff_minimap(value)
	get_tree().call_group(DiffPanel.GROUP, &"set_minimap_enabled", value)


## All files mode in History (every file of the commit in one scroll),
## saved.
func _set_history_all_files(value: bool) -> void:
	Core.set_history_all_files(value)
	get_tree().call_group(CommitDetails.GROUP, &"set_all_files", value)


## All files mode in Compare (every file of what is selected in one scroll),
## saved.
func _set_compare_all_files(value: bool) -> void:
	Core.set_compare_all_files(value)
	get_tree().call_group(CompareView.GROUP, &"set_all_files", value)


## All files mode in Changes, saved.
func _set_changes_all_files(value: bool) -> void:
	Core.set_changes_all_files(value)
	get_tree().call_group(ChangesView.GROUP, &"set_changes_all_files", value)


## All files mode in a shelf's files, saved.
func _set_shelf_all_files(value: bool) -> void:
	Core.set_shelf_all_files(value)
	get_tree().call_group(ChangesView.GROUP, &"set_shelf_all_files", value)


func _toggle_history_compact() -> void:
	_set_history_compact(not Core.history_compact())


## Compact (one-line) or detailed (two-line) rows in History and File
## history, saved.
func _set_history_compact(value: bool) -> void:
	Core.set_history_compact(value)
	get_tree().call_group(HistoryView.GROUP, &"set_compact", value)


## The filter field holding the focus, or null.
func _focused_filter_field() -> FilterField:
	var node: Node = get_viewport().gui_get_focus_owner()
	while node != null and not node is FilterField:
		node = node.get_parent()
	return node as FilterField


## The button Alt+Up opens: the focused field's version, else Files'; null
## without one.
func _shown_version_button() -> VersionButton:
	var field: FilterField = _focused_filter_field()
	if field != null:
		return field.lead_button() as VersionButton
	var view: WorktreeView = current_view()
	if view == null or view.view != WorktreeView.View.FILES or view.session == null or not view.session.is_ready():
		return null
	return view.files_view().version_button()


## History's search lists only the matching commits, or highlights them.
func _set_history_only_matches(value: bool) -> void:
	Core.set_history_only_matches(value)
	get_tree().call_group(HistoryView.GROUP, &"set_only_matches", value)


func _toggle_history_graph() -> void:
	var value: bool = not Core.history_graph()
	Core.set_history_graph(value)
	get_tree().call_group(HistoryView.GROUP, &"set_show_graph", value)


func _set_theme(choice: String) -> void:
	Core.set_theme_choice(choice)
	ThemeManager.apply(self)


func _on_system_theme_changed() -> void:
	if Core.theme_choice() == "system":
		ThemeManager.refresh(self)


func _show_about() -> void:
	about_dialog().show_about()


## File → Open recent: opening an already-open repository focuses its tab.
func _recent_entries() -> Array[Dictionary]:
	var entries: Array[Dictionary] = []
	var recent: PackedStringArray = Core.recent_repos(RECENT_MENU)
	var labels: PackedStringArray = Paths.short_labels(recent)
	for i: int in recent.size():
		var path: String = recent[i]
		entries.append({"label": labels[i], "tooltip": path, "run": func() -> void: open_repo(path)})
	return entries


## Palette entries besides actions: check out a branch of the current
## worktree, show a worktree of an open repository, open a recent repository.
func _palette_entries() -> Array[Dictionary]:
	var entries: Array[Dictionary] = []
	var page: RepoTab = current_page()
	_palette_load_files()
	if page != null and page.session != null and page.session.is_ready():
		for ref: Dictionary in page.session.branch_refs():
			if bool(ref["is_head"]):
				continue
			var local: bool = String(ref["kind"]) == "branch"
			var branch_name: String = String(ref["short_name"])
			var full: String = String(ref["name"])
			var ops: RepoOps = page.ops()
			entries.append({
				"label": tr("Check out: %s") % branch_name,
				"key": "branch:%s:%s" % [page.key(), full],
				"detail": tr("branch") if local else tr("remote branch"),
				"run": (func() -> void: ops.checkout_branch(branch_name)) if local
						else (func() -> void: ops.checkout_remote(full)),
			})
	for tab: RepoTab in _pages:
		entries.append({
			"label": tr("Go to: %s") % tab.title(),
			"key": "repo:%s" % tab.key(),
			"detail": tr("repository"),
			"run": func() -> void: _tabs.current_tab = _tab_of(tab),
		})
		for wt: Dictionary in tab.worktrees():
			if bool(wt["is_main"]) or bool(wt["bare"]):
				continue
			var path: String = String(wt["path"])
			entries.append({
				"label": tr("Go to: %s · %s") % [tab.title(), String(wt["name"])],
				"key": "worktree:%s" % path,
				"detail": tr("worktree") + " · " + String(wt["branch"]),
				"run": func() -> void:
					_tabs.current_tab = _tab_of(tab)
					tab.show_worktree(path),
			})
	for entry: Dictionary in _recent_entries():
		entries.append({"label": tr("Open recent: %s") % String(entry["label"]), "detail": String(entry["tooltip"]),
			"key": "recent:%s" % String(entry["tooltip"]), "run": entry["run"]})
	return entries


## The selected worktree's view when its session can answer the palette's
## file queries, else null.
func _palette_view() -> WorktreeView:
	var view: WorktreeView = current_view()
	if view == null or view.session == null or not view.session.is_ready():
		return null
	return view


## The palette's files matching `query` in the selected worktree, best
## first, each with its score (`RepoSession.palette_files`).
func _palette_file_entries(query: String, limit: int) -> Array[Dictionary]:
	var entries: Array[Dictionary] = []
	var view: WorktreeView = _palette_view()
	if view == null:
		return entries
	var repo: String = current_page().key()
	for file: Dictionary in view.session.palette_files(query, limit):
		var entry: Dictionary = _palette_file_entry(view, repo, String(file["path"]), String(file["code"]))
		entry["score"] = int(file["score"])
		entries.append(entry)
	return entries


## The palette's last row while searching: Search files for 'query' in the
## selected worktree, or `{}` without a ready repository.
func _palette_search_entry(query: String) -> Dictionary:
	var view: WorktreeView = _palette_view()
	if view == null:
		return {}
	return {"label": tr("Search files for '%s'") % query, "icon": AppTheme.icon(&"Search"), "run": func() -> void:
			if view.session != null and view.session.is_ready():
				view.open_search(query)}


## The entries of the recent file picks `keys` (`file:<repo>:<path>`) that
## belong to the current repository and still exist in the selected worktree.
func _palette_recent_files(keys: PackedStringArray) -> Array[Dictionary]:
	var entries: Array[Dictionary] = []
	var view: WorktreeView = _palette_view()
	if view == null:
		return entries
	var repo: String = current_page().key()
	var prefix: String = "file:%s:" % repo
	var wanted: PackedStringArray = PackedStringArray()
	for key: String in keys:
		if key.begins_with(prefix):
			wanted.append(key.substr(prefix.length()))
	if wanted.is_empty():
		return entries
	var codes: Dictionary[String, String] = {}
	for file: Dictionary in view.session.change_codes(wanted):
		codes[String(file["path"])] = String(file["code"])
	for path: String in view.session.palette_paths_present(wanted):
		entries.append(_palette_file_entry(view, repo, path, codes.get(path, "")))
	return entries


## A palette entry for file `path` of `view`'s worktree (change code `code`,
## "" when unchanged): its name, its folder as the detail and, for a changed
## file, the status icon. Running it opens the working copy's file in Files,
## a deleted one in Changes.
func _palette_file_entry(view: WorktreeView, repo: String, path: String, code: String) -> Dictionary:
	var entry: Dictionary = {
		"label": path.get_file(),
		"detail": path.get_base_dir(),
		"key": "file:%s:%s" % [repo, path],
		"path": path,
		"icon": AppTheme.icon(&"TextFile"),
		"run": func() -> void: _palette_open_file(view, path),
	}
	if not code.is_empty():
		entry["icon"] = FileRowPainter.code_icon(code)
		entry["icon_color"] = FileRowPainter.code_color(self, code)
	return entry


func _palette_open_file(view: WorktreeView, path: String) -> void:
	if not is_instance_valid(view) or view.session == null:
		return
	var changed: Array[Dictionary] = view.session.change_codes(PackedStringArray([path]))
	view.steps.run(func() -> void:
		if not changed.is_empty() and String(changed[0]["code"]) == "D":
			view.show_view(WorktreeView.View.CHANGES)
			if view.changes().reveal_path(path):
				return
		view.open_in_files(path))


## Lists the selected worktree's tracked files for the palette (again when
## the last list is old) and refreshes the palette when they land.
func _palette_load_files() -> void:
	var view: WorktreeView = _palette_view()
	if view == null:
		return
	if not view.session.search_changed.is_connected(_on_palette_files_landed):
		view.session.search_changed.connect(_on_palette_files_landed)
	view.session.load_history_paths()


func _on_palette_files_landed() -> void:
	if _palette.visible and not _palette.search_text().is_empty():
		_palette.refresh()


## Compare: the view, its bar, and the ways in: ref menus,
## History's commits and Branch → Compare….
## File history: opening a file's history from whatever view has
## a file in focus, and what a version in it offers.
func _register_file_history_actions() -> void:
	var page: Callable = func() -> WorktreeView: return current_view()
	var is_ready: Callable = func() -> bool:
		return page.call() != null and page.call().session != null and page.call().session.is_ready()
	var has_open: Callable = func() -> bool:
		return is_ready.call() and page.call().file_view().has_history()
	var shown: Callable = func() -> bool:
		return has_open.call() and page.call().view == WorktreeView.View.FILE
	var target: Callable = func() -> Dictionary:
		return page.call().file_history_target() if is_ready.call() else {}
	var no_history: Callable = _says("No file history open")
	# File history's empty state: the palette lists files, a pick opens one.
	Actions.register(&"file_history.choose", "Choose file…", "File history",
			func() -> void:
				var view: WorktreeView = page.call()
				_palette_load_files()
				_palette.open_files(func(path: String) -> void:
					if is_instance_valid(view):
						view.open_file_history(path)),
			PackedStringArray(), is_ready, _repo_block)
	Actions.register(&"file_history.open", "File history", "File history",
			func() -> void:
				var file: Dictionary = target.call()
				page.call().open_file_history(String(file["path"]), String(file["start"]), String(file["start_name"]),
						int(file.get("line", -1))),
			PackedStringArray(["Ctrl+Shift+H"]),
			func() -> bool: return target.call().has("path"),
			func() -> String: return tr(String(target.call().get("reason", "Select a file"))))
	var blaming: Callable = shown
	Actions.register(&"blame.before", "Blame before this commit", "Blame",
			func() -> void: page.call().file_view().blame_before(), PackedStringArray(),
			func() -> bool: return blaming.call() and page.call().file_view().can_blame_before(),
			func() -> String:
				return page.call().file_view().blame_before_reason() if blaming.call() else tr("No blame open"))
	Actions.register(&"blame.show_changes", "Show changes", "Blame",
			func() -> void: page.call().file_view().show_blame_changes(), PackedStringArray(),
			func() -> bool: return blaming.call() and page.call().file_view().can_show_blame_changes(),
			func() -> String:
				return page.call().file_view().show_blame_changes_reason() if blaming.call() else tr("No blame open"))
	# Line history: the selected lines of the blame, a diff or Search's
	# preview, in the panel under it.
	var lines: Callable = func() -> Dictionary:
		return page.call().line_history_target() if is_ready.call() else {}
	Actions.register(&"line_history.open", "Line history", "File history",
			func() -> void: page.call().open_line_history(lines.call(), not Actions.by_pointer()),
			PackedStringArray(["Ctrl+Alt+H"]),
			func() -> bool: return lines.call().has("from"),
			func() -> String: return tr(String(lines.call().get("reason", "Select a line"))))
	# Its selected row's menu.
	var line_row: Callable = func() -> Dictionary:
		return page.call().line_history_row() if is_ready.call() else {}
	var line_commit: Callable = func() -> String: return String(line_row.call().get("oid", ""))
	var has_commit: Callable = func() -> bool: return not line_commit.call().is_empty()
	var no_commit: Callable = func() -> String:
		return tr("Open Line history first" if line_row.call().is_empty() else "Not committed yet")
	Actions.register(&"line_history.show_changes", "Show changes", "File history",
			func() -> void: page.call().show_line_changes(), PackedStringArray(), has_commit, no_commit)
	Actions.register(&"line_history.blame", "Blame this version", "File history",
			func() -> void: page.call().blame_line_version(), PackedStringArray(),
			func() -> bool: return not line_row.call().is_empty() and int(line_row.call().get("from", 0)) > 0,
			func() -> String:
				return tr("Open Line history first" if line_row.call().is_empty() else "It deleted the lines"))
	Actions.register(&"line_history.show_in_history", "Open in History", "File history",
			func() -> void: page.call().show_line_commit(), PackedStringArray(), has_commit, no_commit)
	Actions.register(&"line_history.copy_hash", "Copy commit hash", "File history",
			func() -> void: page.call().ops().copy_hash(line_commit.call()), PackedStringArray(), has_commit, no_commit)
	Actions.register(&"line_history.copy_short_hash", "Copy short commit hash", "File history",
			func() -> void: _copy(ShortHash.of(line_commit.call())), PackedStringArray(), has_commit, no_commit)
	Actions.register(&"line_history.copy_subject", "Copy commit subject", "File history",
			func() -> void: _copy(String(line_row.call()["subject"])), PackedStringArray(), has_commit, no_commit)
	Actions.register(&"line_history.copy_message", "Copy commit message", "File history",
			func() -> void:
				var row: Dictionary = line_row.call()
				var body: String = String(row["body"])
				_copy(String(row["subject"]) + ("\n\n" + body if not body.is_empty() else "")),
			PackedStringArray(), has_commit, no_commit)
	_register_web(&"line_history.open_web", "Open commit on the web", "File history",
			func() -> Dictionary:
				return page.call().session.commit_web_page(line_commit.call(), "") if has_commit.call() else {},
			func() -> String: return "" if has_commit.call() else "Not committed yet")
	Actions.register(&"blame.toggle_ignore_whitespace", "Ignore whitespace in blame", "Blame",
			func() -> void:
				Core.set_blame_ignore_whitespace(not Core.blame_ignore_whitespace())
				get_tree().call_group(FileView.GROUP, &"refresh_blame_options"))
	for follow: Array in [[&"blame.follow_off", "off", "Don't follow moved lines in blame"],
			[&"blame.follow_file", "file", "Follow lines moved within the file in blame"],
			[&"blame.follow_files", "files", "Follow lines moved from other files in blame"]]:
		var id: String = String(follow[1])
		var action_id: StringName = StringName(follow[0])
		Actions.register(action_id, String(follow[2]), "Blame",
				func() -> void:
					Core.set_blame_follow(id)
					get_tree().call_group(FileView.GROUP, &"refresh_blame_options"))
		Actions.set_checked(action_id, func() -> bool: return Core.blame_follow() == id, true)
	var skip: ActionRegistry.Action = Actions.register(&"blame.toggle_skip", "Skip this commit in blame", "Blame",
			func() -> void: page.call().file_view().toggle_skip(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().file_view().can_toggle_skip(),
			func() -> String:
				return page.call().file_view().toggle_skip_reason() if shown.call() else tr("No blame open"))
	skip.menu_label = "Skip this commit"
	skip.dynamic_label = func() -> String:
		return page.call().file_view().toggle_skip_label() if shown.call() else ""
	Actions.register(&"blame.clear_skips", "Clear skipped commits", "Blame",
			func() -> void: page.call().file_view().clear_skips(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().file_view().can_clear_skips(),
			_says("No commits skipped by you"))
	Actions.register(&"view.file_history", "File history", "View",
			func() -> void: page.call().show_view(WorktreeView.View.FILE), PackedStringArray(),
			is_ready, _repo_block)
	Actions.register(&"file_history.close", "Close file history", "File history",
			func() -> void: page.call().close_file_history(), PackedStringArray(), has_open, no_history)
	Actions.register(&"file_history.start", "Read history from…", "File history",
			func() -> void: page.call().file_view().choose_start(), PackedStringArray(), shown, no_history)
	Actions.register(&"file_history.compare_versions", "Compare versions", "File history",
			func() -> void: page.call().file_view().compare_versions(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().file_view().can_compare_versions(),
			_says("Ctrl+click a second version"))
	Actions.register(&"file_history.restore", "Restore version", "File history",
			func() -> void: page.call().file_view().restore(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().file_view().can_restore(),
			func() -> String:
				return page.call().file_view().restore_reason() if shown.call() else tr("No file history open"))
	Actions.register(&"file_history.open_version", "Open version", "File history",
			func() -> void: page.call().file_view().open_version(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().file_view().can_open_version(),
			_says("Select a version"))
	Actions.register(&"file_history.show_in_history", "Open in History", "File history",
			func() -> void: page.call().file_view().show_in_history(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().file_view().can_show_in_history(),
			_says("Select one version"))
	Actions.register(&"file_history.copy_hash", "Copy commit hash", "File history",
			func() -> void: page.call().ops().copy_hash(page.call().file_view().target_commit()),
			PackedStringArray(),
			func() -> bool: return shown.call() and not page.call().file_view().target_commit().is_empty(),
			_says("Select a version"))


## The Files view (FILES_VIEW.md): showing and closing it, its tree's option
## and what its tabs offer.
func _register_files_actions() -> void:
	var page: Callable = func() -> WorktreeView: return current_view()
	var is_ready: Callable = func() -> bool:
		return page.call() != null and page.call().session != null and page.call().session.is_ready()
	var files: Callable = func() -> FilesView: return page.call().files_view()
	var shown: Callable = func() -> bool:
		return is_ready.call() and page.call().view == WorktreeView.View.FILES
	var not_shown: Callable = func() -> String: return _view_block(WorktreeView.View.FILES)
	Actions.register(&"view.files", "Files", "View",
			func() -> void: page.call().show_view(WorktreeView.View.FILES), PackedStringArray(), is_ready, _repo_block)
	# In the file and folder menus; from the keyboard also without a file: then
	# it shows Files, in Files its tree.
	var target: Callable = func() -> Dictionary: return page.call().files_target() if is_ready.call() else {}
	Actions.register(&"files.open", "Open in Files", "Files",
			func() -> void: page.call().open_files_target(target.call()), PackedStringArray(["Ctrl+Shift+E"]),
			func() -> bool: return target.call().has("spec"),
			func() -> String: return _or(_repo_block(), String(target.call().get("reason", "Select a file"))))
	Actions.get_action(&"files.open").shortcut_else = func() -> StringName:
		return &"" if target.call().has("path") else &"view.files"
	Actions.register(&"files.close", "Close files", "Files",
			func() -> void: page.call().close_files(), PackedStringArray(),
			func() -> bool:
				return is_ready.call() and page.call().is_shown(WorktreeView.View.FILES) \
						and (not WorktreeView.is_pinned(WorktreeView.View.FILES) or files.call().has_content()),
			func() -> String: return _or(_repo_block(), "No file open"))
	Actions.register(&"files.show_ignored", "Show ignored files", "Files",
			func() -> void: Core.set_files_show_ignored(not Core.files_show_ignored()), PackedStringArray(),
			func() -> bool: return shown.call() and files.call().is_working(),
			func() -> String: return _or(not_shown.call(), "Only in the working copy"))
	var changed: Callable = func() -> bool:
		return shown.call() and files.call().is_working() and files.call().is_changed()
	Actions.register(&"files.show_changes", "Show the file's changes", "Files",
			func() -> void: page.call().show_changes_of(files.call().current_path()),
			PackedStringArray(), changed, func() -> String: return _or(not_shown.call(), "Select a changed file"))
	Actions.set_visible(&"files.show_changes", changed)
	# The change the caret is on; in the text's menu only then.
	var on_change: Callable = func() -> bool: return shown.call() and files.call().is_on_change()
	var can_toggle: Callable = func() -> bool: return shown.call() and files.call().can_toggle_change()
	Actions.register(&"files.toggle_change", "Open change", "Files",
			func() -> void: files.call().toggle_change(), PackedStringArray(["Alt+Enter"]), can_toggle,
			func() -> String:
				return _or(not_shown.call(), _unread_reason(files.call().change_reason()) if is_ready.call() else ""))
	Actions.get_action(&"files.toggle_change").dynamic_label = func() -> String:
		return "Close change" if shown.call() and files.call().closes_change() else ""
	Actions.set_visible(&"files.toggle_change", can_toggle)
	Actions.register(&"files.discard_change", "Discard change", "Files",
			func() -> void: files.call().discard_change(), PackedStringArray(),
			func() -> bool: return shown.call() and String(files.call().discard_reason()).is_empty(),
			func() -> String: return _or(not_shown.call(), _unread_reason(files.call().discard_reason()) if is_ready.call() else ""))
	Actions.set_visible(&"files.discard_change", on_change)
	Actions.register(&"files.show_change", "Show the change in Changes", "Files",
			func() -> void:
				page.call().show_changes_of(files.call().current_path(), files.call().caret_line() + 1),
			PackedStringArray(), on_change,
			func() -> String:
				return _or(not_shown.call(), _unread_reason(files.call().change_reason()) if is_ready.call() else ""))
	Actions.set_visible(&"files.show_change", on_change)
	# The tabs' menu; it opens on the current tab.
	var tab: Callable = func() -> Dictionary: return files.call().current_tab() if shown.call() else {}
	var has_tab: Callable = func() -> bool: return not tab.call().is_empty()
	var no_tab: Callable = func() -> String: return _or(not_shown.call(), "No file open")
	var is_preview: Callable = func() -> bool: return bool(tab.call().get("preview", false))
	Actions.register(&"files.keep_tab", "Keep file open", "Files",
			func() -> void: files.call().keep_tab(int(tab.call()["id"])), PackedStringArray(), is_preview,
			func() -> String: return "Already kept open" if has_tab.call() else String(no_tab.call()))
	Actions.set_visible(&"files.keep_tab", is_preview)
	Actions.register(&"files.close_tab", "Close file", "Files",
			func() -> void: files.call().close_tab(int(tab.call()["id"])), PackedStringArray(["Ctrl+W"]), has_tab,
			no_tab)
	# Also with one file open, where they do nothing: the keys don't go on to
	# the repository tabs.
	Actions.register(&"files.next_tab", "Next file tab", "Files", func() -> void: files.call().step_tab(true),
			PackedStringArray(["Ctrl+Tab"]), has_tab, no_tab)
	Actions.register(&"files.previous_tab", "Previous file tab", "Files",
			func() -> void: files.call().step_tab(false), PackedStringArray(["Ctrl+Shift+Tab"]), has_tab, no_tab)
	for entry: Array in [[&"files.close_others", "Close other files", "others", "No other files open"],
			[&"files.close_right", "Close files to the right", "right", "No files to the right"],
			[&"files.close_all", "Close all files", "all", "No file open"]]:
		var which: String = entry[2]
		var none: String = entry[3]
		Actions.register(entry[0], entry[1], "Files",
				func() -> void: files.call().close_tabs(which), PackedStringArray(),
				func() -> bool: return shown.call() and not files.call().tabs_to_close(which).is_empty(),
				func() -> String: return none if has_tab.call() else String(no_tab.call()))


## `why` a change can't be acted on, or that the host the last commit is still
## to be read from can't be reached.
func _unread_reason(why: String) -> String:
	var host: String = current_page().disconnected_host() if current_page() != null else ""
	return tr("Disconnected from %s") % host if why == "Reading the last commit" and not host.is_empty() else why


## Whether Back returns to the name before in the Definitions tab: it has
## the keyboard, and a name was followed there.
func _goes_back_in_definitions() -> bool:
	var view: WorktreeView = current_view()
	return view != null and view.focused_panel() == DefinitionsTab.ID and view.definitions_tab().can_go_back()


func _go_back() -> void:
	if _goes_back_in_definitions():
		current_view().definitions_tab().go_back()
	else:
		current_page().go(false)


## The mouse's back and forward buttons, wherever the pointer is.
func _input(event: InputEvent) -> void:
	var button: InputEventMouseButton = event as InputEventMouseButton
	if button == null or not button.button_index in [MOUSE_BUTTON_XBUTTON1, MOUSE_BUTTON_XBUTTON2]:
		return
	get_viewport().set_input_as_handled()
	if button.pressed:
		Actions.run_by_pointer(&"nav.back" if button.button_index == MOUSE_BUTTON_XBUTTON1 else &"nav.forward")


## Search in repo (SEARCH.md): opening it (Ctrl+Shift+F with the selected
## text, History's commit menu), stepping through its matches, folding its
## files and what a match offers.
func _register_search_actions() -> void:
	var page: Callable = func() -> WorktreeView: return current_view()
	var search: Callable = func() -> SearchView: return current_view().search()
	var is_ready: Callable = func() -> bool:
		return page.call() != null and page.call().session != null and page.call().session.is_ready()
	var is_open: Callable = func() -> bool:
		return is_ready.call() and search.call().is_open()
	var shown: Callable = func() -> bool:
		return is_open.call() and page.call().view == WorktreeView.View.SEARCH
	var no_search: Callable = _says("No search open")
	var not_shown: Callable = func() -> String:
		if not is_ready.call():
			return _repo_block()
		if shown.call():
			return ""
		return "Switch to Search" if is_open.call() else "No search open"
	# The name at the caret, or the one the menu was opened on, in any text
	# diff, the blame or Search's preview.
	var named: Callable = func() -> Dictionary:
		return page.call().name_target() if is_ready.call() else {"reason": _repo_block()}
	var unnamed: Callable = func() -> String: return String(named.call().get("reason", ""))
	Actions.register(&"definition.open", "Find definition", "Search",
			func() -> void: page.call().find_definition(named.call(), not Actions.by_pointer()),
			PackedStringArray(["F12"]),
			func() -> bool:
				var target: Dictionary = named.call()
				return target.has("name") and not bool(target["shown"]),
			func() -> String: return "Already shown" if bool(named.call().get("shown", false)) else unnamed.call())
	Actions.register(&"definition.uses", "Find uses", "Search",
			func() -> void: page.call().find_uses(String(named.call()["name"])),
			PackedStringArray(["Shift+F12"]), func() -> bool: return named.call().has("name"), unnamed)
	# The Definitions tab: Back, and the selected definition's menu.
	var followed: Callable = func() -> bool:
		var tab: DefinitionsTab = page.call().definitions_tab() if is_ready.call() else null
		return tab != null and tab.can_go_back()
	Actions.register(&"definition.back", "Back to the previous name", "Search",
			func() -> void: page.call().definitions_tab().go_back(), PackedStringArray(), followed,
			_says("Follow a name in a definition first"))
	var no_history: Callable = func() -> String:
		return page.call().definition_reason(false) if is_ready.call() else _repo_block()
	var no_file: Callable = func() -> String:
		return page.call().definition_reason(true) if is_ready.call() else _repo_block()
	var file_there: Callable = func() -> bool: return String(no_file.call()).is_empty()
	Actions.register(&"definition.open_in_files", "Open definition in Files", "Search",
			func() -> void: page.call().open_files_target(page.call().definition_files_target()), PackedStringArray(),
			func() -> bool: return is_ready.call() and not page.call().definition_row().is_empty(),
			_says("Find a definition first"))
	Actions.register(&"definition.file_history", "File history", "Search",
			func() -> void: page.call().show_definition_history(), PackedStringArray(),
			func() -> bool: return String(no_history.call()).is_empty(), no_history)
	Actions.register(&"definition.open_file", "Open", "Search",
			func() -> void: _open_with(&"definition.open_file", {}), PackedStringArray(), file_there, no_file)
	Actions.register(&"definition.show_file", "Show in file manager", "Search",
			func() -> void: OS.shell_show_in_file_manager(page.call().definition_absolute()), PackedStringArray(),
			file_there, no_file)
	Actions.register(&"definition.copy_path", "Copy path", "Search",
			func() -> void: _copy(page.call().definition_absolute()), PackedStringArray(),
			func() -> bool: return is_ready.call() and not page.call().definition_row().is_empty(),
			_says("Find a definition first"))
	Actions.register(&"search.open", "Search in files…", "Search",
			func() -> void: page.call().open_search(page.call().selected_line_text()),
			PackedStringArray(["Ctrl+Shift+F"]), is_ready, _repo_block)
	Actions.register(&"view.search", "Search", "View",
			func() -> void: page.call().show_view(WorktreeView.View.SEARCH), PackedStringArray(), is_ready, _repo_block)
	Actions.register(&"search.close", "Close search", "Search",
			func() -> void: page.call().close_search(), PackedStringArray(), is_open, no_search)
	var has_matches: Callable = func() -> bool: return shown.call() and search.call().has_matches()
	var no_matches: Callable = func() -> String: return _or(not_shown.call(), "No matches")
	# F3 is the find bar's while it is open over the preview: with no match
	# there the key does nothing, the results stay.
	var step: Callable = func(forward: bool) -> void:
		if not (Actions.by_shortcut() and _open_find() != null):
			search.call().step(forward)
	var next: ActionRegistry.Action = Actions.register(&"search.next_match", "Next match", "Search",
			step.bind(true), PackedStringArray(["F3"]), has_matches, no_matches)
	next.in_text_fields = true
	var previous: ActionRegistry.Action = Actions.register(&"search.previous_match", "Previous match", "Search",
			step.bind(false), PackedStringArray(["Shift+F3"]), has_matches, no_matches)
	previous.in_text_fields = true
	var searching: Callable = func() -> bool:
		return current_page() != null and current_page().view == WorktreeView.View.SEARCH
	next.visible = searching
	previous.visible = searching
	Actions.register(&"search.collapse_all", "Collapse all files", "Search",
			func() -> void: search.call().fold_all(true), PackedStringArray(),
			func() -> bool: return shown.call() and search.call().has_fold(false),
			func() -> String: return _or(not_shown.call(), "Every file is collapsed"))
	Actions.register(&"search.expand_all", "Expand all files", "Search",
			func() -> void: search.call().fold_all(false), PackedStringArray(),
			func() -> bool: return shown.call() and search.call().has_fold(true),
			func() -> String: return _or(not_shown.call(), "Every file is expanded"))
	Actions.register(&"search.add_filter", "Add file filter…", "Search",
			func() -> void: current_view().ask_search_filter(), PackedStringArray(), is_ready,
			func() -> String: return _repo_block())
	Actions.register(&"search.clear_options", "Clear search options", "Search",
			func() -> void: search.call().field().clear_options(), PackedStringArray(),
			func() -> bool: return shown.call() and search.call().has_options(),
			func() -> String: return _or(not_shown.call(), "No options on"))
	# Replace (SEARCH.md): Ctrl+H opens the replace row of a working copy's
	# search; Ctrl+Alt+Enter replaces every listed match.
	var can_replace: Callable = func() -> bool: return shown.call() and search.call().can_replace()
	var no_replace: Callable = func() -> String:
		var why: String = not_shown.call()
		return why if not why.is_empty() else String(search.call().replace_reason())
	Actions.register(&"search.replace", "Replace in files", "Search",
			func() -> void: search.call().open_replace(), PackedStringArray(["Ctrl+H"]), can_replace,
			no_replace).in_text_fields = true
	var replacing: Callable = func() -> bool: return can_replace.call() and search.call().is_replacing()
	var replace_all: ActionRegistry.Action = Actions.register(&"search.replace_all", "Replace all in files",
			"Search", func() -> void: search.call().replace_all(), PackedStringArray(["Ctrl+Alt+Enter"]),
			func() -> bool: return replacing.call() and search.call().has_lines(),
			func() -> String:
				var why: String = no_replace.call()
				if not why.is_empty():
					return why
				return "Open the replace row" if not search.call().is_replacing() else "No matches")
	replace_all.visible = replacing
	replace_all.in_text_fields = true
	var has_target: Callable = func() -> bool: return shown.call() and not search.call().target_path().is_empty()
	var no_target: Callable = func() -> String: return _or(not_shown.call(), "Select a match")
	# The working copy's file: a commit's is not on disk.
	var on_disk: Callable = func() -> bool:
		return bool(has_target.call()) and search.call().searched_rev().is_empty()
	var not_on_disk: Callable = func() -> String:
		var why: String = no_target.call()
		return why if not why.is_empty() else ("Not the working copy" if not search.call().searched_rev().is_empty() else "")
	Actions.register(&"search.open_file", "Open", "Search",
			func() -> void: _open_with(&"search.open_file", {}), PackedStringArray(), on_disk, not_on_disk)
	Actions.register(&"search.show_file", "Show in file manager", "Search",
			func() -> void: OS.shell_show_in_file_manager(search.call().target_absolute()), PackedStringArray(),
			on_disk, not_on_disk)
	var has_results: Callable = func() -> bool: return shown.call() and search.call().has_matches()
	var no_results: Callable = func() -> String: return _or(not_shown.call(), "No matches")
	Actions.register(&"search.copy_results", "Copy results", "Search",
			func() -> void: search.call().copy_results("lines", clipboard), PackedStringArray(), has_results,
			no_results)
	Actions.register(&"search.copy_paths", "Copy file paths", "Search",
			func() -> void: search.call().copy_results("paths", clipboard), PackedStringArray(), has_results,
			no_results)
	var commit: Callable = func() -> Dictionary:
		return page.call().commit_target() if is_ready.call() else {}
	Actions.register(&"commit.search", "Search in this commit…", "History",
			func() -> void:
				var target: Dictionary = commit.call()
				page.call().open_search("", {"oid": String(target["hash"]), "subject": String(target.get("subject", ""))}),
			PackedStringArray(), func() -> bool: return not String(commit.call().get("hash", "")).is_empty(),
			func() -> String: return _or(_repo_block(), "Select a commit"))


func _register_compare_actions() -> void:
	var page: Callable = func() -> WorktreeView: return current_view()
	var is_ready: Callable = func() -> bool:
		return page.call() != null and page.call().session != null and page.call().session.is_ready()
	var has_head: Callable = func() -> bool:
		return is_ready.call() and not String(page.call().session.status().get("oid", "")).is_empty()
	var comparing: Callable = func() -> bool:
		return is_ready.call() and page.call().compare().has_comparison()
	var shown: Callable = func() -> bool:
		return comparing.call() and page.call().view == WorktreeView.View.COMPARE
	var no_comparison: Callable = _says("No comparison open")
	var ref: Callable = func() -> Dictionary:
		var target: Dictionary = page.call().ref_target() if is_ready.call() else {}
		return target if String(target.get("type", "")) in ["branch", "remote", "tag"] else {}
	var commit: Callable = func() -> Dictionary:
		return page.call().commit_target() if is_ready.call() else {}
	Actions.register(&"view.compare", "Compare", "View",
			func() -> void: page.call().show_view(WorktreeView.View.COMPARE), PackedStringArray(),
			is_ready, _repo_block)
	Actions.register(&"compare.close", "Close comparison", "Compare",
			func() -> void: page.call().close_compare(), PackedStringArray(), comparing, no_comparison)
	Actions.register(&"compare.recent", "Recent comparisons…", "Compare",
			func() -> void: page.call().compare().show_recent(), PackedStringArray(), shown, no_comparison)
	Actions.register(&"compare.swap", "Swap sides", "Compare",
			func() -> void: page.call().compare().swap(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().compare().can_swap(),
			_says("Working copy stays on the right"))
	Actions.register(&"compare.full_difference", "Include the left side's commits", "Compare",
			func() -> void: page.call().compare().toggle_full_difference(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().compare().can_toggle_full_difference(),
			_says("Every difference already shown"))
	Actions.register(&"compare.versions", "Compare versions commit by commit", "Compare",
			func() -> void: page.call().compare().toggle_versions(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().compare().can_toggle_versions(),
			func() -> String:
				return page.call().compare().versions_reason() if shown.call() else tr("No comparison open"))
	Actions.register(&"compare.pick_left", "Change the left side…", "Compare",
			func() -> void: page.call().compare().pick_side("left"), PackedStringArray(), shown, no_comparison)
	Actions.register(&"compare.pick_right", "Change the right side…", "Compare",
			func() -> void: page.call().compare().pick_side("right"), PackedStringArray(), shown, no_comparison)
	Actions.register(&"compare.all_changes", "All changes", "Compare",
			func() -> void: page.call().compare().focus_commit(""), PackedStringArray(),
			func() -> bool: return shown.call() and not page.call().compare().focused_commit().is_empty(),
			_says("All changes already selected"))
	Actions.register(&"compare.restore_left", "Restore file from the left side", "Compare",
			func() -> void: page.call().compare().restore("left"), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().compare().can_restore("left"),
			_says("Select a file"))
	Actions.register(&"compare.restore_right", "Restore file from the right side", "Compare",
			func() -> void: page.call().compare().restore("right"), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().compare().can_restore("right"),
			func() -> String:
				return tr("Already your files") \
						if shown.call() and bool(page.call().compare().shown_request().get("working", false)) \
						else tr("Select a file"))
	Actions.register(&"compare.cherry_pick", "Cherry-pick selected commits…", "Compare",
			func() -> void: page.call().compare().cherry_pick(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().compare().can_cherry_pick(),
			func() -> String: return page.call().compare().cherry_pick_reason() if shown.call() else tr("No comparison open"))
	Actions.register(&"compare.revert", "Revert selected commits…", "Compare",
			func() -> void: page.call().compare().revert(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().compare().can_revert(),
			func() -> String: return page.call().compare().revert_reason() if shown.call() else tr("No comparison open"))
	Actions.register(&"compare.merge", "Merge into the current branch…", "Compare",
			func() -> void:
				var target: Dictionary = page.call().compare().merge_target()
				page.call().ops().merge_into_current(String(target["target"]), String(target["shown"])),
			PackedStringArray(),
			func() -> bool: return shown.call() and page.call().compare().can_merge(),
			func() -> String:
				return page.call().compare().merge_reason() if shown.call() else tr("No comparison open"))
	# The right side into the left one, from Compare's bar.
	_register_pull_request(&"compare.create_pr", "Compare",
			func() -> String: return String(page.call().compare().pull_request_sides().get("branch", "")) \
					if shown.call() else "",
			func() -> String: return String(page.call().compare().pull_request_sides().get("base", "")) \
					if shown.call() else "")
	Actions.register(&"compare.save_patch", "Save as patch…", "Compare",
			func() -> void: page.call().compare().save_patch(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().compare().patch_reason().is_empty(),
			func() -> String:
				return page.call().compare().patch_reason() if shown.call() else tr("No comparison open"))
	Actions.register(&"compare.save_file_patch", "Save file as patch…", "Compare",
			func() -> void: page.call().compare().save_file_patch(), PackedStringArray(),
			func() -> bool: return shown.call() and page.call().compare().file_patch_reason().is_empty(),
			func() -> String:
				return page.call().compare().file_patch_reason() if shown.call() else tr("No comparison open"))
	Actions.register(&"compare.copy_hash", "Copy commit hash", "Compare",
			func() -> void:
				var commits: Array[Dictionary] = page.call().compare().selected_commits()
				page.call().ops().copy_hash(String(commits[-1]["oid"])),
			PackedStringArray(),
			func() -> bool: return shown.call() and not page.call().compare().selected_commits().is_empty(),
			_says("Select a commit"))
	# All files mode: every file of the comparison in one scroll of cards.
	Actions.register(&"compare.all_files", "Show all files of the comparison", "Compare",
			func() -> void: _set_compare_all_files(not Core.compare_all_files()))
	var compare_streaming: Callable = func() -> bool:
		return shown.call() and page.call().compare().all_files()
	var compare_not_streaming: Callable = func() -> String:
		return _or(_view_block(WorktreeView.View.COMPARE), "Turn on All files")
	Actions.register(&"compare.collapse_all", "Collapse all files", "Compare",
			func() -> void: page.call().session.stream_collapse_all("compare"), PackedStringArray(),
			compare_streaming, compare_not_streaming)
	Actions.register(&"compare.expand_all", "Expand all files", "Compare",
			func() -> void: page.call().session.stream_expand_all("compare"), PackedStringArray(),
			compare_streaming, compare_not_streaming)
	Actions.register(&"branch.compare", "Compare…", "Branches",
			func() -> void: page.call().open_compare(page.call().current_side(), "", true, "", "right"),
			PackedStringArray(["Ctrl+Shift+C"]), has_head, _says("No commits yet"))
	Actions.register(&"compare.with_current", "Compare with current branch", "Compare",
			func() -> void:
				page.call().open_compare(page.call().current_side(), String(ref.call()["name"]), false),
			PackedStringArray(),
			func() -> bool:
				return has_head.call() and not ref.call().is_empty() and not bool(ref.call().get("is_head", false)),
			_says("Pick another branch or tag"))
	Actions.register(&"compare.with", "Compare with…", "Compare",
			func() -> void:
				page.call().open_compare(page.call().current_side(), String(ref.call()["name"]), false, "", "left"),
			PackedStringArray(),
			func() -> bool: return has_head.call() and not ref.call().is_empty(),
			_says("Pick a branch or tag"))
	Actions.register(&"commit.compare_working", "Compare with working copy", "History",
			func() -> void: page.call().open_compare(String(commit.call()["hash"]), "", true),
			PackedStringArray(),
			func() -> bool:
				return not commit.call().is_empty() and page.call().history().selected_pair().is_empty(),
			_says("Select a commit in History"))
	Actions.register(&"commit.compare_with", "Compare with…", "History",
			func() -> void:
				page.call().open_compare(page.call().current_side(), String(commit.call()["hash"]), false, "", "left"),
			PackedStringArray(),
			func() -> bool:
				return has_head.call() and not commit.call().is_empty() \
						and page.call().history().selected_pair().is_empty(),
			_says("Select a commit in History"))
	Actions.register(&"history.compare_selected", "Compare commits", "History",
			func() -> void:
				var pair: PackedStringArray = page.call().history().selected_pair()
				page.call().open_compare(pair[0], pair[1], false),
			PackedStringArray(),
			func() -> bool:
				return is_ready.call() and page.call().view == WorktreeView.View.HISTORY \
						and not page.call().history().selected_pair().is_empty(),
			_says("Ctrl+click a second commit"))
	# Two selected commits compare with each other; one compares with the rest.
	var pair_selected: Callable = func() -> bool:
		return page.call() != null and not page.call().history().selected_pair().is_empty()
	Actions.set_visible(&"history.compare_selected", pair_selected)
	for id: StringName in [&"commit.compare_working", &"commit.compare_with"]:
		Actions.set_visible(id, func() -> bool: return not pair_selected.call())
