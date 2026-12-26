class_name WorktreeView
extends Control
## One worktree of a repository tab (UX.md): the Branch and Sync buttons
## and the Changes | History | Shelves switch, the banner of an operation in
## progress, and the Changes or History panes. Owns the worktree's
## RepoSession and the RepoOps that run its operations, builds the context
## menus of branches, ref labels, commits and worktree chips from the action
## registry, and dims its panes while a job changes its files.

## The title, branch or state may have changed.
signal state_changed()
## Something the user should read (from the operations).
signal notice(title: String, message: String)
## A worktree should show (a branch checked out there, a new task).
signal worktree_open_requested(path: String)
## A Restack stopped on conflicts in worktree `path`: show it on its resolver.
signal worktree_conflicts_requested(path: String)
## A commit or label was dropped on `branch`, checked out in worktree `path`:
## show that worktree and run `run(ops: RepoOps)` there.
signal worktree_run_requested(path: String, branch: String, run: Callable)
## A worktree is about to be removed: its view should close.
signal worktree_close_requested(path: String)
## The worktree's folder was deleted outside gitbello: the tab closes the
## view, or calls `show_missing`.
signal worktree_missing(path: String)
## The user confirmed deleting a worktree (see `RepoOps.delete_requested`).
signal worktree_delete_requested(path: String, force: bool, branch: String, remote: String, loose: Dictionary,
		shelve: bool)
## Show shelf `oid` in the worktree on screen (every worktree lists it).
signal worktree_shelf_requested(oid: String)
## The user asked to move a worktree (see `RepoOps.move_requested`).
signal worktree_move_requested(from: String, to: String, undo: bool)
## Land a worktree as `spec` says (see `RepoOps.run_land`).
signal worktree_land_requested(spec: Dictionary)
## A missing worktree was found (see `RepoOps.worktree_located`).
signal worktree_located(from: String, to: String)

enum View { HISTORY, CHANGES, SHELVES, COMPARE, FILE, SEARCH, FILES }

const SYNC_MENU: Array[StringName] = [&"sync.fetch", &"", &"sync.pull_merge", &"sync.pull_rebase", &"",
	&"sync.push", &"sync.force_push", &"sync.create_pr", &"", &"sync.compare_versions"]
## Jobs that change the worktree's files: its panes dim while they run.
const BLOCKING: Dictionary[String, String] = {
	"checkout": "Switching branches",
	"shelve": "Shelving",
	"restore shelf": "Restoring the shelf",
	"restore shelf file": "Restoring the shelved file",
	"pull": "Pulling",
	"fast-forward branches": "Fast-forwarding",
	"undo fast-forward": "Undoing the fast-forward",
	"cherry-pick": "Cherry-picking",
	"revert": "Reverting",
	"reset": "Resetting",
	"abort": "Aborting",
	"merge": "Merging",
	"rebase": "Rebasing",
	"undo rebase": "Undoing the rebase",
	"edit history": "Editing history",
	"continue": "Continuing",
	"skip": "Skipping the commit",
	"undo commit": "Undoing the commit",
}
## What the banner says an operation does.
const DOING: Dictionary[String, String] = {
	"merge": "Merging", "rebase": "Rebasing", "cherry_pick": "Cherry-picking",
	"revert": "Reverting", "bisect": "Bisecting", "am": "Applying patches",
}
## How long a blocking job runs before the panes dim.
const OVERLAY_DELAY: float = 0.3
## What the Sync button says and shows per `RepoOps.sync_state()`.
const SYNC_ICONS: Dictionary[String, StringName] = {
	"publish": &"GitPush", "push": &"GitPush", "pull": &"GitPull", "sync": &"Reload", "fetch": &"GitFetch",
	"force_push": &"StatusWarning",
}

## The view last chosen in the shown worktree: every worktree and tab shows it
## when it is selected. At launch, the view saved last (`start_view`); a
## worktree that does not show it shows its first pinned view.
static var shared_view: View = View.HISTORY
## The views whose content a restart brings back (`save_views`).
const RESTORED_VIEWS: Array[View] = [View.COMPARE, View.FILE, View.SEARCH, View.FILES]
## The views of diffs, whose caret and scroll Back puts back (`ViewPlaces`).
const DIFF_VIEWS: Array[View] = [View.HISTORY, View.CHANGES, View.SHELVES, View.COMPARE]
## Each view's id in the saved layout (`Core.view_layout()`).
const VIEW_IDS: Dictionary[View, String] = {
	View.CHANGES: "changes", View.HISTORY: "history", View.SHELVES: "shelves", View.COMPARE: "compare",
	View.FILE: "file_history", View.SEARCH: "search", View.FILES: "files",
}
## The switch's layout, read once from the config: every view in its order,
## and the pinned ones (always shown; the others show while open).
static var _order: Array[View] = []
static var _pinned: Array[View] = []
static var _started: bool = false
## Where the pane sizes are saved: one set for every tab and worktree.
const PANES_KEY: String = "gitbello:panes"
## Every worktree view, so a resized pane resizes them all.
const GROUP: StringName = &"worktree_views"
## Sizes once saved per repository, read once to start the app-wide ones.
const PANE_NAMES: Array[String] = ["sidebar_width", "shelves_files_width", "details_height", "details_files_width"]
const OLD_SIDEBAR_NAMES: Array[String] = ["history_width", "changes_width", "shelves_width"]
## How far from a removed line Open in Files looks for one still there.
const KEPT_LINE_ROWS: int = 2000
## The version's name is cut to this on the button that opens a file in it.
const OPEN_IN_LENGTH: int = 24
## Why git refuses a folder for its owner (`safe.directory`).
const UNTRUSTED_TEXT: String = "Another account owns this folder, so git won't open it."

var session: RepoSession = null
var view: View = View.HISTORY
## Shows job progress and results; set before `setup`.
var feedback: Feedback = null
## Runs what Back returns from; the repository tab gives all its worktrees one.
var steps: Steps = Steps.new():
	set(value):
		steps = value
		_history.steps = value
		_file_view.steps = value
		_files.steps = value
## Where this view is, and going back there.
var places: ViewPlaces = ViewPlaces.new(self)

var _ops: RepoOps = RepoOps.new()
var _menu: ActionMenu = ActionMenu.new()
## What the open context menu is about; actions see it through `ref_target`
## and `commit_target` while the menu builds and runs.
var _menu_ref: Dictionary = {}
var _menu_commit: Dictionary = {}
var _menu_active: bool = false
## The popup list the context menu shows over, which closes when an entry
## runs (see `show_ref_menu_over`), or null.
var _menu_host: Window = null
var _sync_menu: ActionMenu = ActionMenu.new()
var _popover: BranchPopover = BranchPopover.new()
var _switch: HBoxContainer = HBoxContainer.new()
## Asks before Files switches version (`open_in_files`) and about a deleted
## file; made when first asked.
var _files_question: FormDialog = null
## What the running `RepoSession.locate_file` answers: `{job, view, then}`.
var _locating: Dictionary = {}
## The switch's buttons with the view action each runs.
var _switch_actions: Dictionary[Button, StringName] = {}
## Each view's button and its tab (the × of a view opened on demand).
var _buttons: Dictionary[View, Button] = {}
var _tabs: Dictionary[View, ClosableViewTab] = {}
## The views opened on demand in this worktree (shown while open).
var _opened: Dictionary[View, bool] = {}
## ⋯ at the switch's end: the views' popover.
var _manage_button: Button = Button.new()
var _views_popover: ViewsPopover = null
## The shelves counted last, or -1 before the worktree's are read: a new
## shelf opens Shelves.
var _shelf_count: int = -1
## Whether the worktree was left with saved views (`_restore_views`): then
## Shelves is open or closed as it was, rather than opening on its shelves.
var _has_saved_views: bool = false
## What `RESTORED_VIEWS` showed when the worktree was left, brought back the
## first time each shows (`_restore_shown`).
var _pending_restore: Dictionary[View, Dictionary] = {}
## Each view's name (the English key its button shows), and whether its
## button shows it now: when the header row does not fit, the tabs show
## icons only (the current one keeps its name if that fits).
var _labels: Dictionary[View, String] = {}
var _named: Dictionary[View, bool] = {}
var _fit_queued: bool = false
var _history_button: Button = Button.new()
var _changes_button: Button = Button.new()
var _shelves_button: Button = Button.new()
var _shelves_badge: CountBadge = CountBadge.new()
## Shown while a comparison is open, with a × inside it.
var _compare_button: Button = Button.new()
var _compare_tab: ClosableViewTab = null
var _compare: CompareView = CompareView.new()
## Shown while a file's history is open, with a × inside it.
var _file_button: Button = Button.new()
var _file_tab: ClosableViewTab = null
var _file_view: FileView = FileView.new()
## Shown while Search is open, with a × inside it.
var _search_button: Button = Button.new()
var _search_tab: ClosableViewTab = null
var _search: SearchView = SearchView.new()
var _files_button: Button = Button.new()
var _files_tab: ClosableViewTab = null
var _files: FilesView = FilesView.new()
## The shared view this worktree could not show yet (Shelves before its
## shelves are read), shown once it can.
var _wanted: View = View.HISTORY
var _has_wanted: bool = false
## The number of changed files on the Changes button.
var _changes_badge: CountBadge = CountBadge.new()
## The blocking job the overlay shows, or -1.
var _overlay_job: int = -1
## The running Trust this folder job, or -1.
var _trust_job: int = -1
var _overlay_doing: String = ""
var _overlay_detail: String = ""
## One left-column width shared by Changes, History and Shelves.
var _sidebar_width: int = 0
## The panel under each view's diff, made when it first opens.
var _panels: Dictionary[View, BottomPanel] = {}
## The diff each panel was last opened from (freed cards come and go).
var _panel_diffs: Dictionary[View, WeakRef] = {}
## The latest `_go_to_lines`, so a newer one ends the wait of the last.
var _line_jump: int = 0
## The stack bar over History and Changes, while the branch is in a stack.
var _stack_bar: StackBar = StackBar.new()

@onready var _layout: Control = %Layout
@onready var _history: HistoryView = %History
@onready var _changes: ChangesView = %Changes
@onready var _header_bar: PanelContainer = %HeaderBar
@onready var _view_tabs: Container = %ViewTabs
## New worktree…, before the branch button: shown while the tab's worktree
## strip is hidden (`set_new_worktree_shown`).
var _new_worktree_button: Button = Button.new()
@onready var _branch_button: BigButton = %BranchButton
@onready var _sync_button: BigButton = %SyncButton
@onready var _banner: Control = %Banner
@onready var _banner_icon: TextureRect = %BannerIcon
@onready var _banner_label: Label = %BannerLabel
## The banner's text: what runs, the rebase step as a pill, the commit's
## subject (dimmed) and what is left; laid out by hand so the subject shortens
## first, then what runs.
var _banner_text: Control = Control.new()
var _banner_step: Label = Label.new()
var _banner_subject: Label = Label.new()
var _banner_status: Label = Label.new()
@onready var _abort_button: Button = %AbortButton
var _continue_button: Button = Button.new()
var _skip_button: Button = Button.new()
var _resolver_button: Button = Button.new()
@onready var _overlay: Control = %Overlay
@onready var _overlay_label: Label = %OverlayLabel
@onready var _overlay_progress: ProgressBar = %OverlayProgress
@onready var _overlay_cancel: Button = %OverlayCancel
@onready var _error_panel: Control = %ErrorPanel
@onready var _error_label: Label = %ErrorLabel
@onready var _trust_button: Button = %TrustButton


func _ready() -> void:
	add_to_group(GROUP)
	_trust_button.icon = Actions.icon(&"repo.trust_folder")
	_trust_button.pressed.connect(func() -> void: Actions.run_action(&"repo.trust_folder", _trust_button))
	_build_banner_text()
	# Under the header, over the operation banner.
	_banner.add_sibling(_stack_bar)
	_banner.get_parent().move_child(_stack_bar, _banner.get_index())
	_stack_bar.branch_menu_requested.connect(_on_stack_branch_menu)
	_stack_bar.fork_menu_requested.connect(_on_stack_fork_menu)
	_stack_bar.stack_menu_requested.connect(func(at: Vector2) -> void:
		_menu_ref = {}
		_menu_commit = {}
		show_menu(Menus.stack_items(), at))
	_stack_bar.worktree_requested.connect(func(path: String) -> void: worktree_open_requested.emit(path))
	_stack_bar.undo_requested.connect(func(job: int) -> void: _ops.undo_restack(job))
	_stack_bar.delete_requested.connect(func(branch: String) -> void: _ops.delete_merged(branch))
	_switch.theme_type_variation = &"ViewSwitch"
	var group: ButtonGroup = ButtonGroup.new()
	_changes_button.add_child(_changes_badge)
	_shelves_button.add_child(_shelves_badge)
	for entry: Array in [[_changes_button, "Changes", View.CHANGES, &"view.changes", &""],
			[_history_button, "History", View.HISTORY, &"view.history", &""],
			[_files_button, "Files", View.FILES, &"view.files", &"files.close"],
			[_shelves_button, "Shelves", View.SHELVES, &"view.shelves", &""],
			[_compare_button, "Compare", View.COMPARE, &"view.compare", &"compare.close"],
			[_file_button, "File history", View.FILE, &"view.file_history", &"file_history.close"],
			[_search_button, "Search", View.SEARCH, &"view.search", &"search.close"]]:
		var button: Button = entry[0]
		var which: View = entry[2]
		var action_id: StringName = entry[3]
		button.text = entry[1]
		_labels[which] = entry[1]
		_named[which] = true
		button.icon = Actions.icon(action_id)
		button.toggle_mode = true
		button.focus_mode = Control.FOCUS_NONE
		button.button_group = group
		button.theme_type_variation = &"ViewTab"
		button.pressed.connect(func() -> void: Actions.run_by_pointer(action_id, button))
		_switch_actions[button] = action_id
		_buttons[which] = button
		var badge: CountBadge = null
		if which == View.CHANGES:
			badge = _changes_badge
		elif which == View.SHELVES:
			badge = _shelves_badge
		_tabs[which] = ClosableViewTab.new(button, entry[4], close_view.bind(which), badge)
		# Dragged along the switch, it moves among the pinned or the open views.
		button.set_drag_forwarding(_switch_drag_data.bind(which), _can_drop_on_tab.bind(which),
				_drop_on_tab.bind(which))
		# The shortcut in the tooltip is the button's place among the shown ones.
		button.visibility_changed.connect(_update_switch_tooltips)
		_switch.add_child(button)
	_compare_tab = _tabs[View.COMPARE]
	_file_tab = _tabs[View.FILE]
	_search_tab = _tabs[View.SEARCH]
	_files_tab = _tabs[View.FILES]
	_manage_button.icon = AppTheme.icon(&"More")
	_manage_button.theme_type_variation = &"ViewTab"
	_manage_button.focus_mode = Control.FOCUS_NONE
	_manage_button.pressed.connect(func() -> void: Actions.run_by_pointer(&"view.manage", _manage_button))
	_switch.add_child(_manage_button)
	Actions.actions_changed.connect(_update_switch_tooltips)
	_arrange_switch()
	_view_tabs.add_child(_switch)
	var row: Control = _view_tabs.get_parent() as Control
	row.resized.connect(_queue_fit_switch)
	row.minimum_size_changed.connect(_queue_fit_switch)
	resized.connect(_queue_fit_switch)
	for pane: Control in [_file_view, _compare, _search, _files]:
		pane.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		pane.hide()
		_changes.add_sibling(pane)
	_compare.closed.connect(_on_closable_closed.bind(_compare_tab, View.COMPARE))
	_compare.label_menu_requested.connect(_on_label_menu)
	_file_view.closed.connect(_on_closable_closed.bind(_file_tab, View.FILE))
	_file_view.label_menu_requested.connect(_on_label_menu)
	_file_view.compare_requested.connect(func(left: String, right: String, path: String) -> void:
		# In quotes, the filter shows that file alone (`set_compare_filter`).
		open_compare(left, right, false, "exact", "", "\"%s\"" % path))
	_file_view.history_requested.connect(show_in_history)
	_search.closed.connect(_on_closable_closed.bind(_search_tab, View.SEARCH))
	_files.closed.connect(_on_closable_closed.bind(_files_tab, View.FILES))
	add_child(_ops)
	_ops.notice.connect(func(title_text: String, message: String) -> void: notice.emit(title_text, message))
	_ops.open_requested.connect(func(path: String) -> void: worktree_open_requested.emit(path))
	_ops.conflicts_requested.connect(func(path: String) -> void:
		if Paths.same(path, worktree_path()):
			show_conflicts()
		else:
			worktree_conflicts_requested.emit(path))
	_ops.close_requested.connect(func(path: String) -> void: worktree_close_requested.emit(path))
	_ops.delete_requested.connect(func(path: String, force: bool, branch: String, remote: String,
			loose: Dictionary, shelve: bool) -> void:
		worktree_delete_requested.emit(path, force, branch, remote, loose, shelve))
	_ops.shelf_requested.connect(func(oid: String) -> void: worktree_shelf_requested.emit(oid))
	_ops.move_requested.connect(func(from: String, to: String, undo: bool) -> void:
		worktree_move_requested.emit(from, to, undo))
	_ops.land_requested.connect(func(spec: Dictionary) -> void: worktree_land_requested.emit(spec))
	_ops.worktree_located.connect(func(from: String, to: String) -> void: worktree_located.emit(from, to))
	add_child(_menu)
	_menu.auto_run = false
	_menu.chosen.connect(_on_menu_chosen)
	_menu.popup_hide.connect(func() -> void:
		if _menu.get_parent() != self:
			_menu.reparent(self)
		# After the entry's `id_pressed`, which closes the host.
		set_deferred(&"_menu_host", null))
	add_child(_sync_menu)
	_sync_menu.origin = _sync_button
	_sync_menu.tooltip_for = _sync_explanation
	add_child(_popover)
	_popover.branch_chosen.connect(_on_branch_chosen)
	_popover.delete_requested.connect(_on_branch_delete_key)
	_popover.menu_requested.connect(func(ref: Dictionary, at: Vector2) -> void:
		_menu.reparent(_popover)
		show_ref_menu.call_deferred(ref, at))
	_popover.new_branch_requested.connect(func() -> void: Actions.run_action(&"branch.new", _branch_button))
	_popover.new_worktree_requested.connect(_on_branch_new_worktree)
	_history.commit_menu_requested.connect(_on_commit_menu)
	_history.label_menu_requested.connect(_on_label_menu)
	_history.notice.connect(notice.emit)
	_connect_drag(_history.drag())
	_branch_button.icon = AppTheme.icon(&"GitBranch")
	_branch_button.pressed.connect(open_branches)
	_branch_button.menu_requested.connect(open_branches)
	_new_worktree_button.icon = Actions.icon(&"task.new")
	_new_worktree_button.theme_type_variation = &"BigIconButton"
	_new_worktree_button.focus_mode = Control.FOCUS_NONE
	_new_worktree_button.pressed.connect(func() -> void: Actions.run_by_pointer(&"task.new", _new_worktree_button))
	_new_worktree_button.hide()
	_branch_button.add_sibling(_new_worktree_button)
	_branch_button.get_parent().move_child(_new_worktree_button, _branch_button.get_index())
	_sync_button.pressed.connect(func() -> void: Actions.run_action(&"sync.sync", _sync_button))
	_sync_button.menu_requested.connect(_open_sync_menu)
	_abort_button.icon = Actions.icon(&"operation.abort")
	_abort_button.theme_type_variation = &"DangerTextButton"
	_abort_button.pressed.connect(func() -> void: Actions.run_action(&"operation.abort", _abort_button))
	for entry: Array in [[_resolver_button, "Open resolver", &"operation.open_resolver"],
			[_skip_button, "Skip", &"operation.skip"], [_continue_button, "Continue", &"operation.continue"]]:
		var button: Button = entry[0]
		var id: StringName = entry[2]
		button.text = entry[1]
		button.icon = Actions.icon(id)
		button.pressed.connect(func() -> void: Actions.run_action(id, button))
		_abort_button.add_sibling(button)
		_abort_button.get_parent().move_child(button, _abort_button.get_index())
	_continue_button.theme_type_variation = &"PrimaryButton"
	_popover.merge_chosen.connect(func(ref: Dictionary) -> void:
		_ops.merge_into_current(String(ref["name"]), String(ref["short"])))
	_popover.stack_on_chosen.connect(func(branch: String, ref: Dictionary) -> void:
		_ops.stack_on(branch, String(ref["short"])))
	_ops.changes_requested.connect(func(conflicts: bool) -> void:
		show_view(View.CHANGES)
		if conflicts:
			_changes.open_first_conflict())
	_ops.compare_requested.connect(func(target: String) -> void:
		open_compare(current_side(), target, false))
	# Rewording in place in History's details (UX.md History editing).
	var header: CommitHeader = _history.details().header()
	header.edit_check = func() -> bool:
		return view == View.HISTORY and is_visible_in_tree() and Actions.is_enabled(&"commit.reword_inline") \
				and String(commit_target().get("hash", "")) == header.commit_oid()
	header.reword_requested.connect(func(oid: String, summary: String, body: String, then: Callable) -> void:
		_ops.reword_inline(oid, summary, body, then))
	# A hash in a commit message: History goes to it (from Compare and File
	# history too), listing all branches when the current one lacks it.
	header.commit_link_clicked.connect(func(oid: String) -> void: _history.reveal_commit(oid, false))
	for other: CommitHeader in [_compare.details_header(), _file_view.details_header()]:
		other.commit_link_clicked.connect(func(oid: String) -> void: show_in_history(oid, false))
	_ops.reworded.connect(func(oid: String) -> void:
		if view == View.HISTORY:
			steps.quietly(_history.reveal_commit.bind(oid, true)))
	_ops.message_suggested.connect(func(summary: String, body: String) -> void:
		_changes.commit_box().suggest_message(summary, body))
	_overlay_cancel.pressed.connect(func() -> void:
		if _overlay_job >= 0:
			session.cancel_job(_overlay_job))
	var panes: Array[SplitContainer] = [_history, _changes, _history.details(), _history.details().files_split(),
			_changes.shelf_files_split(), _compare.files_split(), _compare.details_split(),
			_compare.files_diff_split(), _file_view.files_split(), _file_view.details_split(), _search.files_split(),
			_files.files_split()]
	for pane: SplitContainer in panes:
		pane.drag_ended.connect(_on_split_dragged.bind(pane))
	if not _started:
		_started = true
		shared_view = start_view()
	_apply_view(shared_view)


## Takes ownership of `value` (adds it as a child) and shows its worktree.
func setup(value: RepoSession) -> void:
	session = value
	if session.get_parent() == null:
		add_child(session)
	_history.session = session
	_changes.session = session
	_compare.session = session
	_compare.feedback = feedback
	_compare.ops = _ops
	_compare.date_format = _history.commit_list().date_text
	_file_view.session = session
	_file_view.feedback = feedback
	_file_view.ops = _ops
	_file_view.date_format = _history.commit_list().date_text
	_search.session = session
	_search.feedback = feedback
	_search.unsaved = _changes.unsaved()
	_files.session = session
	_files.feedback = feedback
	_files.unsaved = _changes.unsaved()
	# A deleted branch that both read is said to be gone once.
	_files.lost_versions = _search.lost_versions
	_changes.feedback = feedback
	_changes.ops = _ops
	_ops.session = session
	_ops.feedback = feedback
	_ops.unsaved = _changes.unsaved()
	_popover.session = session
	_stack_bar.session = session
	for sig: Signal in [session.opened, session.badge_changed, session.status_changed, session.refs_changed,
			session.worktrees_changed, session.operation_changed, session.stashes_changed]:
		sig.connect(_on_state)
	# Resolved files are counted after the status that staged them; Open
	# resolver hides while a conflict is shown.
	session.selection_changed.connect(_update_banner)
	# The banner names a Restack waiting on this worktree's rebase.
	session.restack_paused_changed.connect(_update_banner)
	session.diff_changed.connect(_update_banner)
	# Whether a diverged branch was rewritten (Force push) arrives with HEAD's info.
	session.head_changed.connect(_update_header)
	session.reach_changed.connect(_update_header)
	session.fetch_times_changed.connect(_update_header)
	session.file_tree_changed.connect(_on_tree_changed)
	session.file_located.connect(_on_file_located)
	_on_tree_changed("changes")
	if not Core.auto_fetch_paused_changed.is_connected(_on_auto_fetch_paused):
		Core.auto_fetch_paused_changed.connect(_on_auto_fetch_paused)
	session.open_failed.connect(_on_open_failed)
	session.opened.connect(_on_opened)
	if not Core.repository_job_finished.is_connected(_on_trust_finished):
		Core.repository_job_finished.connect(_on_trust_finished)
	session.missing.connect(_on_missing)
	session.job_started.connect(_on_job_started)
	session.job_progress.connect(_on_job_progress)
	session.job_finished.connect(func(job: int, _label: String, _ok: bool, _error: Dictionary) -> void:
		_on_job_ended(job))
	session.job_cancelled.connect(func(job: int, _label: String) -> void: _on_job_ended(job))
	session.opened.connect(_restore_widths)
	_restore_widths()
	_restore_views()
	_on_state()
	var error: Dictionary = session.open_error()
	if not error.is_empty():
		_on_open_failed(error)


func repo_path() -> String:
	return session.repo_path() if session != null else ""


## The worktree's folder (the session's toplevel once known).
func worktree_path() -> String:
	if session == null:
		return ""
	var top: String = session.toplevel()
	return top if not top.is_empty() else session.repo_path()


func history() -> HistoryView:
	return _history


func compare() -> CompareView:
	return _compare


func compare_button() -> Button:
	return _compare_button


## Opens a comparison of `left` with `right` (or the working copy) in the
## Compare view; `pick` opens that side's picker (`left` or `right`) at once,
## its choice replacing this comparison; `filter` shows only the files whose
## path contains it.
func open_compare(left: String, right: String, working: bool, mode: String = "", pick: String = "",
		filter: String = "") -> void:
	if session == null:
		return
	steps.run(func() -> void:
		_open_tab(View.COMPARE)
		_pending_restore.erase(View.COMPARE)
		_compare.open(left, right, working, mode, filter)
		show_view(View.COMPARE))
	if not pick.is_empty():
		_compare.pick_side.call_deferred(pick)


## What the current branch is called as a side: its name, else HEAD.
func current_side() -> String:
	var branch: String = session.current_branch() if session != null else ""
	return branch if not branch.is_empty() else "HEAD"


func close_compare() -> void:
	close_view(View.COMPARE)


func compare_close_button() -> Button:
	return _compare_tab.close


## Compare, File history or Search closed: pinned, it stays and shows its
## empty state; opened on demand, its button goes and the view it was opened
## from shows again.
func _on_closable_closed(_tab: ClosableViewTab, which: View) -> void:
	_pending_restore.erase(which)
	if _panels.has(which):
		for content: StringName in _panels[which].open_contents():
			_panels[which].close_content(content)
	if is_pinned(which):
		save_views()
		return
	_close_tab(which)


# --- Search -------------------------------------------------------------

func search() -> SearchView:
	return _search


func search_button() -> Button:
	return _search_button


func search_close_button() -> Button:
	return _search_tab.close


## Opens Search with `text` in its field (else the last search's), searching
## the commit `scope` names (`{oid, subject}`) or, with an empty one, the
## working copy; null keeps what it searched. `paths` (files and folders
## ending in `/`) replace its path chips; null keeps them.
func open_search(text: String = "", scope: Variant = null, paths: Variant = null) -> void:
	if session == null:
		return
	steps.run(func() -> void:
		_open_tab(View.SEARCH)
		_pending_restore.erase(View.SEARCH)
		_search.open(text, scope, paths)
		show_view(View.SEARCH))
	_search.focus_field()


## What Search in ▸ searches from the view on screen's file menus: the
## commit History shows (`{oid, subject}`), Compare's right side (a commit,
## or `{}` for the working copy), the version Files shows, `{}` for Changes;
## null in Search (it keeps its own).
func search_in_scope() -> Variant:
	match view:
		View.HISTORY:
			var details: CommitDetails = _history.details()
			if details.commit_oid().is_empty():
				return {}
			return {"oid": details.commit_oid(), "subject": details.summary_text()}
		View.COMPARE:
			return _compare.search_scope()
		View.FILES:
			if _files.is_working():
				return {}
			# A shelf's commit has its tracked files.
			return {"oid": _files.version_oid() if _files.is_shelf() else _files.version(), "subject": _files.version_subject()}
		View.SEARCH:
			return null
	return {}


## Opens Search on every use of `name_text`, in the version on screen
## (`search_in_scope`).
func find_uses(name_text: String) -> void:
	if session == null:
		return
	var scope: Variant = search_in_scope()
	steps.run(func() -> void:
		_open_tab(View.SEARCH)
		_pending_restore.erase(View.SEARCH)
		_search.open_uses(name_text, scope)
		show_view(View.SEARCH))
	_search.focus_field()


## Looks up where the name of `target` (`name_target`) is defined, in the
## panel under the view's diff; `move_focus` puts the keyboard in it.
func find_definition(target: Dictionary, move_focus: bool = true) -> void:
	if session == null or not target.has("name"):
		return
	var panel: BottomPanel = panel_of(view)
	var diff: DiffView = _named_diff()
	# A name in the panel's own code: the panel stays on its diff.
	if not panel.is_ancestor_of(diff):
		_panel_diffs[view] = weakref(diff)
	(panel.content_of(DefinitionsTab.ID) as DefinitionsTab).open_on(target)
	panel.show_content(DefinitionsTab.ID, move_focus)


## View `which`'s Definitions while its tab is open, or null.
func definitions_tab(which: View = view) -> DefinitionsTab:
	if not _panels.has(which) or not _panels[which].open_contents().has(DefinitionsTab.ID):
		return null
	return _panels[which].content_of(DefinitionsTab.ID) as DefinitionsTab


## The selected definition of the current view (`DefinitionsTab.menu_row`).
func definition_row() -> Dictionary:
	var tab: DefinitionsTab = definitions_tab()
	return tab.menu_row() if tab != null else {}


## The selected definition's file in the working copy, or "" without one.
func definition_absolute() -> String:
	var tab: DefinitionsTab = definitions_tab()
	return tab.absolute_path() if tab != null else ""


## Why the selected definition has no file history or no file on disk to
## open (`on_disk`), a key, or "".
func definition_reason(on_disk: bool) -> String:
	var row: Dictionary = definition_row()
	if row.is_empty():
		return "Find a definition first"
	var source: String = String(row["source"])
	if on_disk:
		return "Not the working copy" if not source.is_empty() and not source.begins_with(":") else ""
	return "Not committed yet" if source.is_empty() and _search.is_untracked(String(row["path"])) else ""


## File history of the selected definition's file in the version it was
## found in, on its line.
func show_definition_history() -> void:
	var row: Dictionary = definition_row()
	if row.is_empty():
		return
	var source: String = String(row["source"])
	if source.begins_with(":") or source in ["HEAD", String(session.status().get("oid", ""))]:
		source = ""
	open_file_history(String(row["path"]), source, "", int(row["line"]) - 1)


## The name at the caret of the focused diff, blame or preview (or the one
## its menu was opened on) and the version it is read in: `{name, path,
## source ("" the working copy, ":index", or a commit), line (from 1),
## column, follow (picked in the code of the Definitions tab), shown (it is
## the name that tab shows)}`; `{reason}` without one. A removed line is read in the old version.
func name_target() -> Dictionary:
	if session == null or not session.is_ready():
		return {"reason": "Loading the repository"}
	var diff: DiffView = _named_diff()
	if diff == null or not diff.is_visible_in_tree():
		return {"reason": "Open a text diff first"}
	var found: Dictionary = diff.caret_name()
	if found.is_empty():
		return {"reason": "Put the caret on a name"}
	var row: int = int(found["row"])
	var side: int = int(found["side"])
	var shown: Dictionary = diff.side_line(row, side)
	var old_side: bool = int(shown.get("new", 0)) <= 0 or (diff.side_by_side and side == 0 and int(shown.get("old", 0)) > 0)
	var version: Dictionary = _version_of(diff, old_side)
	var tab: DefinitionsTab = DefinitionsTab.of(diff)
	return {"name": found["name"], "path": version["path"], "source": version["source"],
		"line": int(shown.get("old" if old_side else "new", 0)), "column": diff.file_column(row, int(found["start"])),
		"follow": tab != null, "shown": tab != null and tab.info().get("name") == found["name"]}


## The diff names are read in: the focused one, else the view's.
func _named_diff() -> DiffView:
	var focused: DiffView = get_viewport().gui_get_focus_owner() as DiffView
	if focused != null and is_ancestor_of(focused):
		return focused
	return _search.preview() if view == View.SEARCH else focused_diff()


## The file and version `diff` shows on its old or new side: `{path, source}`.
func _version_of(diff: DiffView, old_side: bool) -> Dictionary:
	if diff is BlameView:
		var blamed: Dictionary = session.blame_info()
		return {"path": String(blamed.get("path", "")), "source": String(blamed.get("oid", ""))}
	if diff is SearchPreview:
		return {"path": _search.target_path(), "source": String(session.repo_search_preview_info().get("rev", ""))}
	if DefinitionsTab.of(diff) != null:
		return DefinitionsTab.of(diff).menu_row()
	var lines_tab: LineHistoryTab = line_history_tab()
	if lines_tab != null and diff == lines_tab.code():
		return lines_tab.shown_version(old_side)
	var panel: DiffPanel = DiffPanel.of(diff)
	var info: Dictionary = panel.diff_info() if panel != null else {}
	var kind: String = String(info.get("kind", ""))
	var source: String = ""
	if old_side:
		match kind:
			"unstaged":
				source = ":index"
			"staged", "head":
				source = "HEAD"
			_:
				source = String(info.get("parent", ""))
	elif kind == "staged":
		source = ":index"
	elif kind == "commit":
		source = String(info.get("oid", ""))
	elif kind == "file":
		source = _files.version_oid()
	return {"path": String(info.get("old_path" if old_side else "path", "")), "source": source}


## The file Search in ▸ and Leave out ▸ list: Search's file under the menu,
## else the file a file menu acts on.
func search_in_file() -> String:
	if view == View.SEARCH:
		return _search.target_path()
	if view == View.FILES:
		return _files.current_path()
	return String(file_history_target().get("path", ""))


## Shows Search and opens its kinds of filter (`search.add_filter`).
func ask_search_filter() -> void:
	if session == null:
		return
	open_search()
	_search.open_filter_menu()


func close_search() -> void:
	close_view(View.SEARCH)


# --- Files --------------------------------------------------------------

func files_view() -> FilesView:
	return _files


func files_button() -> Button:
	return _files_button


func files_close_button() -> Button:
	return _files_tab.close


## Shows Files on the file or folder (`src/app/`) at `path` of version `spec`
## ("" for the working copy, a branch's or tag's full name, a commit's hash or
## `shelf:<hash>`) called `version_name` ("" for its short name), on `line`
## (from 1; 0 for none) with the caret on the name `word` there ("" for the
## line), in the preview tab. Every way in from another view
## goes through here. With files open in another version it asks first: switch,
## or open it in the version shown when that has it; then it asks about what is
## unsaved in the view on screen. Cancel changes nothing.
func open_in_files(path: String, spec: String = "", line: int = 0, version_name: String = "",
		word: String = "") -> void:
	if session == null or path.is_empty():
		return
	take_back(View.FILES)
	if session.files_tabs().is_empty() or session.files_shows(spec):
		_open_now_in_files(path, spec, line, word)
		return
	_locate(path, PackedStringArray(), func(in_files: bool, _last: Dictionary) -> void:
		_ask_version(path, spec, line, version_name, word, in_files))


func _open_now_in_files(path: String, spec: String, line: int, word: String = "") -> void:
	if session == null or _asks_to_leave(View.FILES, _open_now_in_files.bind(path, spec, line, word)):
		return
	steps.run(func() -> void:
		_open_tab(View.FILES)
		if path.ends_with("/"):
			show_view(View.FILES)
			_files.open_folder_at(spec, path)
			return
		_files.open_at(spec, path, line, word)
		show_view(View.FILES))


## Looks for `path` in the version Files shows and for the last commit with
## it going back from `revs` (`RepoSession.locate_file`); `then(in_files:
## bool, last: Dictionary)` is told, unless another view shows by then or
## something else was asked.
func _locate(path: String, revs: PackedStringArray, then: Callable) -> void:
	_locating = {"view": view, "then": then, "job": session.locate_file(path, revs)}
	if int(_locating["job"]) < 0:
		_locating = {}


func _on_file_located(job: int, in_files: bool, last: Dictionary, error: Dictionary) -> void:
	if int(_locating.get("job", -1)) != job:
		return
	var asked: Dictionary = _locating
	_locating = {}
	if not error.is_empty() and feedback != null and feedback.toasts != null:
		feedback.toasts.show_toast("Cannot open the file", String(error.get("message", error.get("title", ""))))
	elif view == int(asked["view"]) and is_visible_in_tree():
		(asked["then"] as Callable).call(in_files, last)


## Asks before Files leaves the version its tabs are open in for `spec`.
func _ask_version(path: String, spec: String, line: int, version_name: String, word: String,
		in_files: bool) -> void:
	var question: FormDialog = _begin_question("Switch version in Files", "Switch",
			_open_now_in_files.bind(path, spec, line, word))
	question.set_ok_icon(AppTheme.icon(&"Files"))
	_add_version_change(question, spec, version_name)
	if in_files:
		var here: Button = question.set_alternative("Open in the working copy",
				_open_now_in_files.bind(path, _files_spec(), line, word))
		if not _files_spec().is_empty():
			here.text = tr("Open in %s") % ShortHash.cut(_files_version_name(), OPEN_IN_LENGTH)
	question.open()


## Says that `path` is deleted, offering the last commit that has it, `last`
## (`{hash, subject}`).
func _ask_deleted(path: String, last: Dictionary) -> void:
	if last.is_empty():
		if feedback != null and feedback.toasts != null:
			feedback.toasts.show_toast("Deleted, in no commit", path)
		return
	var question: FormDialog = _begin_question("Deleted file", "Open that version",
			_open_now_in_files.bind(path, String(last["hash"]), 0))
	question.set_ok_icon(AppTheme.icon(&"Files"))
	question.add_subject(&"FileDeleted", path, [], "", "", "", "D")
	var subject: String = String(last["subject"])
	question.add_subject(&"GitCommit", subject, [{"text": tr("Last commit with it")}], "", "",
			ShortHash.of(String(last["hash"])))
	if not session.files_tabs().is_empty():
		_add_version_change(question, String(last["hash"]), subject)
	question.open()


func _begin_question(title_key: String, ok_key: String, run: Callable) -> FormDialog:
	if _files_question == null:
		_files_question = (load("res://ui/form_dialog/form_dialog.tscn") as PackedScene).instantiate() as FormDialog
		add_child(_files_question)
	_files_question.begin(title_key, ok_key, func(_values: Dictionary) -> void: run.call())
	_files_question.narrow()
	return _files_question


## The row of `question` saying that Files goes from its version to `spec`.
func _add_version_change(question: FormDialog, spec: String, version_name: String) -> void:
	var count: int = session.files_tabs().size()
	question.add_subject(&"Files", ShortHash.cut(_files_version_name()),
			[{"text": tr("1 tab") if count == 1 else tr("%d tabs") % count}], "→",
			ShortHash.cut(VersionButton.label_of(spec, version_name)))


## The version Files shows, or will once it is back after a restart.
func _files_spec() -> String:
	var info: Dictionary = session.files_info()
	return String(info["restoring"]) if not String(info["restoring"]).is_empty() else String(info["version"])


func _files_version_name() -> String:
	var info: Dictionary = session.files_info()
	return VersionButton.label_of(_files_spec(), "" if not String(info["restoring"]).is_empty()
			or String(info["version"]).is_empty() else String(info["name"]))


## The question Open in Files asks (for tests): before Files switches
## version, or about a deleted file; null when none is open.
func version_question() -> FormDialog:
	return _files_question if _files_question != null and _files_question.visible else null


## The file list beside the view on screen (Changes', a shelf's, a commit's,
## Compare's or Files' tree), or null.
func file_list() -> FoldingFileList:
	match view:
		View.CHANGES:
			return _changes.list()
		View.SHELVES:
			return _changes.shelf_files()
		View.HISTORY:
			return _history.details().files()
		View.COMPARE:
			return _compare.file_list()
		View.FILES:
			return _files.list()
	return null


## The folder the folder actions act on, `src/app/`: the one a menu opened on
## (`FolderTarget`), else the one selected in the view's file list unless the
## focus is in a diff; "" for none.
func target_folder() -> String:
	if FolderTarget.is_set():
		return FolderTarget.path
	var list: FoldingFileList = file_list()
	if list == null or get_viewport().gui_get_focus_owner() is DiffView:
		return ""
	var data: Dictionary = list.row(list.cursor)
	return String(data["path"]).trim_suffix("/") + "/" if FoldingFileList.is_folder(data) else ""


## The file or folder Open in Files opens from the view on screen: `{path
## (a folder's ends in `/`), spec ("" the working copy), name (the version's),
## line (from 1; 0 for where its tab was left)}`, with `deleted` (where to look
## for the last commit that has it, `RepoSession.locate_file`) for a file that
## version doesn't have; {} without a file and in Files. Changes gives the
## working copy, History its commit, Compare the commit it is narrowed to or
## its right side, Shelves the shelf, File history the version shown, Search
## the version searched. The line is the caret's while the text has the focus;
## from a list there is none, but a match's in Search. In the Definitions tab
## it is the selected definition's file.
func files_target() -> Dictionary:
	if session == null or not session.is_ready() or view == View.FILES:
		return {}
	var definitions: DefinitionsTab = definitions_tab()
	var focus: Control = get_viewport().gui_get_focus_owner()
	if not FolderTarget.is_set() and definitions != null and focus != null and definitions.is_ancestor_of(focus):
		return definition_files_target()
	var path: String = ""
	var spec: String = ""
	var version_name: String = ""
	var code: String = ""
	var line: int = 0
	var diff: DiffView = null
	# Where a deleted file still is.
	var before: PackedStringArray = PackedStringArray()
	match view:
		View.CHANGES:
			path = String(file_history_target().get("path", ""))
			for change: Dictionary in session.change_codes(PackedStringArray([path])):
				code = String(change["code"])
			diff = focused_diff()
			before.append("HEAD")
		View.SHELVES:
			var shelf: Dictionary = _changes.selected_shelf()
			var oid: String = String(shelf.get("oid", ""))
			spec = VersionButton.SHELF + oid
			version_name = String(shelf.get("name", ""))
			var panel: DiffPanel = _changes.shown_diff_panel() if _changes.shows_shelf_stream() else null
			path = panel.shown_path() if panel != null else _changes.selected_shelf_file()
			code = _shown_code(panel, _changes.shelf_files())
			diff = _changes.shown_diff_panel().view() if _changes.shown_diff_panel() != null else null
			before.append(oid + "^1")
			if oid.is_empty():
				return {}
		View.HISTORY:
			var details: CommitDetails = _history.details()
			spec = details.commit_oid()
			version_name = details.summary_text()
			if spec.is_empty():
				return {}
			path = details.shown_file()
			code = _shown_code(details.shown_diff_panel() if details.all_files() else null, details.files())
			diff = details.shown_view()
			before.append(spec)
		View.COMPARE:
			var scope: Dictionary = _compare.search_scope()
			spec = String(scope.get("oid", ""))
			version_name = String(scope.get("subject", ""))
			path = _compare.shown_file()
			code = _shown_code(_compare.shown_diff_panel() if _compare.all_files() else null, _compare.file_list())
			diff = _compare.shown_view()
			before.append(spec if not spec.is_empty() else "HEAD")
			before.append(_compare.left_oid())
		View.FILE:
			path = _file_view.version_path()
			spec = _file_view.shown_version()
			var version: Dictionary = _file_view.current_version()
			if String(version.get("oid", "")) == spec:
				version_name = String(version.get("subject", ""))
				code = String(version.get("code", ""))
			diff = _file_view.blame_view()
			before.append(spec if not spec.is_empty() else "HEAD")
		View.SEARCH:
			path = _search.target_path()
			spec = _search.searched_rev()
			version_name = _search.searched_subject()
			diff = _search.preview() if not _search.is_activating() else null
			line = _search.target_line() + 1
	var folder: String = target_folder()
	if not folder.is_empty():
		return {"path": folder, "spec": spec, "name": version_name, "line": 0}
	if path.is_empty():
		return {}
	if code == "D":
		return {"path": path, "spec": spec, "name": version_name, "line": 0, "deleted": before}
	if diff != null and diff.is_visible_in_tree() and diff.has_focus() and diff.cursor >= 0:
		line = diff.cursor + 1 if view in [View.FILE, View.SEARCH] else _kept_line(diff, diff.cursor)
	# A repository inside the worktree is listed as a folder.
	return {"path": path.trim_suffix("/"), "spec": spec, "name": version_name, "line": line}


## The status code of the file on screen: `panel`'s in All files mode, else
## the row's under the cursor of `list`.
func _shown_code(panel: DiffPanel, list: FoldingFileList) -> String:
	if panel != null:
		return String(panel.diff_info().get("code", ""))
	return String(list.row(list.cursor).get("code", ""))


## The line (from 1) of `diff`'s row `row` in the new version; for a removed
## line the nearest one still there, 0 without one.
func _kept_line(diff: DiffView, row: int) -> int:
	for step: int in [1, -1]:
		var at: int = row
		while at >= 0 and at < diff.row_count() and absi(at - row) < KEPT_LINE_ROWS:
			var number: int = int(diff.line(at).get("new", 0))
			if number > 0:
				return number
			at += step
	return 0


## What Open in Files opens of the selected definition (`files_target`).
func definition_files_target() -> Dictionary:
	var row: Dictionary = definition_row()
	if row.is_empty():
		return {}
	var source: String = String(row["source"])
	if source.begins_with(":"):
		source = ""
	elif source == "HEAD":
		source = String(session.status().get("oid", ""))
	return {"path": String(row["path"]), "spec": source, "name": "", "line": int(row["line"]),
		"word": String(definitions_tab().info()["name"])}


## Opens `target` (`files_target`) in Files. A deleted file opens in the
## version Files shows when that has it; else a question offers the last commit
## with it.
func open_files_target(target: Dictionary) -> void:
	if target.has("deleted") and session != null:
		var path: String = String(target["path"])
		take_back(View.FILES)
		_locate(path, target["deleted"] as PackedStringArray, func(in_files: bool, last: Dictionary) -> void:
			if in_files:
				_open_now_in_files(path, _files_spec(), 0)
			else:
				_ask_deleted(path, last))
	elif target.has("spec"):
		open_in_files(String(target["path"]), String(target["spec"]), int(target["line"]), String(target["name"]),
				String(target.get("word", "")))


func close_files() -> void:
	close_view(View.FILES)


## A one-line text selection in the diff or blame on screen (what Search
## starts with), else the word at its drawn caret, else "".
func selected_line_text() -> String:
	var diff: DiffView = null
	match view:
		View.CHANGES:
			diff = _changes.diff_panel().view()
		View.HISTORY:
			diff = _history.details().shown_view()
		View.COMPARE:
			diff = _compare.shown_view()
		View.FILE:
			diff = _file_view.blame_view()
		View.SEARCH:
			diff = _search.preview()
		View.FILES:
			diff = _files.panel().view()
	if diff == null or not diff.is_visible_in_tree():
		return ""
	if not diff.has_selection():
		return diff.word_at_caret()
	var text: String = DiffFind.selection_to_find(diff)
	return text if not text.strip_edges().is_empty() else ""


# --- File history ---------------------------------------------------

func file_view() -> FileView:
	return _file_view


## The switch's History button.
func history_button() -> Button:
	return _history_button


func file_history_button() -> Button:
	return _file_button


func file_history_close_button() -> Button:
	return _file_tab.close


## Opens the history of `path` (repository-relative) in the File history
## view, read from `start` (a revision; "" for HEAD); `start_name` is what
## the view calls a fixed start. Its blame starts on line `line` (0-based;
## -1 for the top).
func open_file_history(path: String, start: String = "", start_name: String = "", line: int = -1) -> void:
	if session == null or path.is_empty():
		return
	steps.run(func() -> void:
		_open_tab(View.FILE)
		_pending_restore.erase(View.FILE)
		_file_view.open(path, start, start_name, line)
		show_view(View.FILE))


func close_file_history() -> void:
	close_view(View.FILE)


## The file the current view has in focus and where its history would be
## read from: `{path, start, start_name, line}` (`start` "" for HEAD), or
## empty without one. Changes and Shelves read from HEAD (Files on a shelf too), History from the
## commit shown (HEAD when it is the current one), Compare from the commit
## it is narrowed to or its right side, the File history view from where its
## history is, Search and Files from the version they read (`{reason}` for a
## file without history: untracked or ignored). `line` is the file's line the diff's caret is
## on (0-based), where a blame starts; -1 without one.
func file_history_target() -> Dictionary:
	if session == null or not session.is_ready():
		return {}
	var path: String = ""
	var start: String = ""
	var start_name: String = ""
	var diff: DiffView = null
	match view:
		View.CHANGES:
			# One file's diff, or the card that has the focus in All files.
			var panel: DiffPanel = _changes.shown_diff_panel()
			var slot: String = _changes.shown_slot()
			path = _changes.current_path() if slot == "changes" else _changes.changes_stream().path_of(panel)
			diff = panel.view() if panel != null else null
		View.SHELVES:
			path = _changes.selected_shelf_file()
		View.FILE:
			var request: Dictionary = _file_view.shown_request()
			path = String(request.get("path", ""))
			start = String(request.get("start", ""))
			start_name = String(request.get("start_name", ""))
			diff = _file_view.blame_view()
		View.HISTORY:
			var details: CommitDetails = _history.details()
			diff = details.shown_view()
			path = details.shown_file()
			if details.commit_oid() != String(session.status().get("oid", "")):
				start = details.commit_oid()
				start_name = details.summary_text()
		View.COMPARE:
			path = _compare.shown_file()
			diff = _compare.shown_view()
			var from: Dictionary = _compare.file_history_start()
			start = String(from["start"])
			start_name = String(from["start_name"])
		View.SEARCH:
			path = _search.target_path()
			var reason: String = _search.file_history_reason()
			if not path.is_empty() and not reason.is_empty():
				return {"reason": reason}
			if not path.is_empty():
				return {"path": path, "start": _search.history_start(), "start_name": _search.searched_subject(),
					"line": _search.target_line()}
		View.FILES:
			path = _files.current_path()
			diff = _files.panel().view()
			if not path.is_empty() and not _files.file_history_reason().is_empty():
				return {"reason": _files.file_history_reason()}
			start = _files.history_start()
			start_name = _files.version_subject() if not start.is_empty() else ""
	if path.is_empty():
		return {}
	var line: int = -1
	if diff != null and diff.is_visible_in_tree() and diff.cursor >= 0:
		var shown: Dictionary = diff.line(diff.cursor)
		line = maxi(int(shown.get("new", 0)), int(shown.get("old", 0))) - 1
	return {"path": path, "start": start, "start_name": start_name, "line": line}


## What Line history reads in the current view: File history's target
## (`file_history_target`) plus the lines, `{path, start, start_name, line,
## lines_path (the file's name in the lines' version), source ("" the
## working copy, ":index", or a commit), from, to (from 1)}`; `{reason}`
## when the focused file or lines have none. The File history view reads
## the blame's lines; a diff its selected lines (else the caret's): their
## new side, or the old side's when only removed lines are picked.
func line_history_target() -> Dictionary:
	if session == null or not session.is_ready():
		return {}
	if view == View.FILE:
		var blamed: Dictionary = _file_view.line_history_lines()
		if blamed.is_empty():
			return {"reason": "Select a blame line"}
		blamed["lines_path"] = blamed["path"]
		blamed.merge(_file_view.shown_request(), true)
		return blamed
	var file: Dictionary = file_history_target()
	if not file.has("path"):
		return file
	if view == View.SEARCH:
		var preview: DiffView = _search.preview()
		var picked: PackedInt32Array = preview.selected_rows()
		if picked.is_empty() and int(file["line"]) >= 0:
			picked.append(int(file["line"]))
		if picked.is_empty():
			return {"reason": "Select a line"}
		file.merge({"lines_path": file["path"], "source": String(file["start"]),
			"from": picked[0] + 1, "to": picked[picked.size() - 1] + 1})
		return file
	var diff: DiffView = focused_diff()
	var panel: DiffPanel = DiffPanel.of(diff)
	if diff == null or panel == null or not diff.is_visible_in_tree():
		return {"reason": "Select a line"}
	var info: Dictionary = panel.diff_info()
	if String(info.get("content", "")) != "text" or bool(info.get("interdiff", false)):
		return {"reason": "Text diffs only"}
	var news: PackedInt32Array = PackedInt32Array()
	var olds: PackedInt32Array = PackedInt32Array()
	var rows: PackedInt32Array = diff.selected_rows()
	if rows.is_empty() and diff.cursor >= 0:
		rows.append(diff.cursor)
	for row: int in rows:
		var shown: Dictionary = diff.line(row)
		if int(shown.get("new", 0)) > 0:
			news.append(int(shown["new"]))
		elif int(shown.get("old", 0)) > 0:
			olds.append(int(shown["old"]))
	if news.is_empty() and olds.is_empty():
		return {"reason": "Select a line"}
	var kind: String = String(info.get("kind", ""))
	if kind == "file" and _files.is_new():
		return {"reason": "No history yet"}
	var old_side: bool = news.is_empty()
	var source: String = ""
	if not old_side:
		if kind == "untracked" or String(info.get("code", "")) == "A":
			return {"reason": "No history yet"}
		match kind:
			"staged":
				source = ":index"
			"commit":
				source = String(info.get("oid", ""))
			"file":
				source = _files.version_oid()
	else:
		match kind:
			"unstaged":
				source = ":index"
			"staged", "head", "amend":
				source = String(session.status().get("oid", ""))
			_:
				source = String(info.get("parent", ""))
		if source.is_empty():
			return {"reason": "No history yet"}
	var numbers: PackedInt32Array = olds if old_side else news
	numbers.sort()
	file.merge({"lines_path": String(info.get("old_path" if old_side else "path", file["path"])),
		"source": source, "from": numbers[0], "to": numbers[numbers.size() - 1], "old_side": old_side})
	if view == View.HISTORY:
		file["shown_commit"] = _history.details().commit_oid()
	return file


## Opens Line history on `target` (`line_history_target`) in the panel under
## the view's diff; `move_focus` puts the keyboard in it.
func open_line_history(target: Dictionary, move_focus: bool = true) -> void:
	if session == null or not target.has("from"):
		return
	var panel: BottomPanel = panel_of(view)
	_panel_diffs[view] = weakref(focused_diff())
	(panel.content_of(LineHistoryTab.ID) as LineHistoryTab).open_on(target)
	panel.show_content(LineHistoryTab.ID, move_focus)


# --- The panel under the diff ---------------------------------------------

## The panel under view `which`'s diff, made with its contents the first
## time it is asked for.
func panel_of(which: View) -> BottomPanel:
	if _panels.has(which):
		return _panels[which]
	var panel: BottomPanel = BottomPanel.new()
	_panels[which] = panel
	panel.active = which == view or not which in [View.CHANGES, View.SHELVES]
	panel.return_focus = _focus_panel_diff.bind(which)
	var split: BottomSplit = _panel_split(which)
	if not split.lines_span.is_valid():
		split.lines_span = _acted_lines
		split.covered_bottom = _covered_bottom
		split.scroll_lines = _scroll_acted_lines
		split.height_changed.connect(func() -> void:
			Core.set_repo_ui_state(PANES_KEY, "panel_height", split.panel_height)
			get_tree().call_group(GROUP, &"_restore_widths"))
	split.add_panel(panel)
	var lines: LineHistoryTab = LineHistoryTab.new(String(View.find_key(which)).to_lower())
	lines.session = session
	lines.lines_requested.connect(_go_to_lines.bind(which))
	panel.add_content(lines)
	lines.drag_ended.connect(_on_split_dragged.bind(lines))
	var definitions: DefinitionsTab = DefinitionsTab.new(String(View.find_key(which)).to_lower())
	definitions.session = session
	definitions.uses_requested.connect(find_uses)
	panel.add_content(definitions)
	definitions.drag_ended.connect(_on_split_dragged.bind(definitions))
	panel.closed.connect(func(id: StringName) -> void:
		if id == LineHistoryTab.ID:
			lines.end()
		elif id == DefinitionsTab.ID:
			definitions.end())
	_restore_panel_sizes(which, pane_sizes(_repo_key()))
	return panel


## View `which`'s Line history while its tab is open, or null.
func line_history_tab(which: View = view) -> LineHistoryTab:
	if not _panels.has(which) or not _panels[which].open_contents().has(LineHistoryTab.ID):
		return null
	return _panels[which].content_of(LineHistoryTab.ID) as LineHistoryTab


## The selected row of the current view's Line history (`LineHistoryTab.menu_row`).
func line_history_row() -> Dictionary:
	var tab: LineHistoryTab = line_history_tab()
	return tab.menu_row() if tab != null else {}


## History on the row's commit, its file selected (as that commit names it).
func show_line_changes() -> void:
	var row: Dictionary = line_history_row()
	show_in_history(String(row.get("oid", "")), _lines_in_head(), String(row.get("path", "")))


## History on the row's commit.
func show_line_commit() -> void:
	show_in_history(String(line_history_row().get("oid", "")), _lines_in_head())


## File history on the row's version, the caret on the lines as they were
## there. In File history the panel stays as it is.
func blame_line_version() -> void:
	var row: Dictionary = line_history_row()
	if row.is_empty():
		return
	var oid: String = String(row["oid"])
	_blame_lines("working" if oid.is_empty() else oid, int(row["from"]) - 1, line_history_tab().opened_on())


## Whether the lines were read from the current branch.
func _lines_in_head() -> bool:
	var tab: LineHistoryTab = line_history_tab()
	return tab == null or String(tab.opened_on().get("start", "")).is_empty()


## The blame of version `which` of `target`'s file on line `line` (0-based).
func _blame_lines(which: String, line: int, target: Dictionary) -> void:
	var shown: Dictionary = _file_view.shown_request()
	steps.run(func() -> void:
		if view != View.FILE or String(shown.get("path", "")) != String(target["path"]) \
				or String(shown.get("start", "")) != String(target["start"]):
			open_file_history(String(target["path"]), String(target["start"]), String(target["start_name"]))
		_file_view.blame_version(which, line))


func _panel_split(which: View) -> BottomSplit:
	match which:
		View.HISTORY:
			return _history.details().panel_split()
		View.COMPARE:
			return _compare.panel_split()
		View.FILE:
			return _file_view.panel_split()
		View.SEARCH:
			return _search.panel_split()
		View.FILES:
			return _files.panel_split()
	return _changes.panel_split()


func _restore_panel_sizes(which: View, saved: Dictionary) -> void:
	_panel_split(which).panel_height = int(saved.get("panel_height",
			get_theme_constant(&"default_height", BottomPanel.THEME_TYPE)))
	for content: StringName in [LineHistoryTab.ID, DefinitionsTab.ID]:
		_panels[which].content_of(content).set_list_width(int(saved.get("panel_list_width",
				get_theme_constant(&"default_list_width", BottomPanel.THEME_TYPE))))


## The diff view `which`'s panel was opened from, while it is on screen.
func _panel_diff(which: View) -> DiffView:
	var diff: DiffView = _panel_diffs[which].get_ref() as DiffView if _panel_diffs.has(which) else null
	return diff if diff != null and diff.is_visible_in_tree() else null


func _focus_panel_diff(which: View) -> void:
	var diff: DiffView = _panel_diff(which)
	if diff != null:
		diff.grab_focus()
	else:
		focus_view()


## The selected lines (or the caret's) of the diff the panel was opened
## from, as `BottomSplit.lines_span`.
func _acted_lines() -> Vector2:
	var diff: DiffView = _panel_diff(view)
	if diff == null or diff.row_count() == 0:
		return Vector2.ZERO
	var rows: PackedInt32Array = diff.selected_rows()
	if rows.is_empty() and diff.cursor >= 0:
		rows.append(diff.cursor)
	if rows.is_empty():
		return Vector2.ZERO
	var from: float = diff.global_position.y - _panel_split(view).global_position.y - diff.scroll_offset()
	return Vector2(from + diff.row_top(rows[0]), from + diff.row_top(rows[rows.size() - 1]) + diff.row_height())


## How much of the diff's bottom its sideways bar lies over.
func _covered_bottom() -> float:
	var diff: DiffView = _panel_diff(view)
	return diff.sideways_bar_height() if diff != null and diff.scroll_axes().x > 0 else 0.0


func _scroll_acted_lines(by: float) -> void:
	var diff: DiffView = _panel_diff(view)
	if diff == null:
		return
	var parent: Node = diff.get_parent()
	while parent != null and not parent is DiffStream:
		parent = parent.get_parent()
	if parent != null:
		(parent as DiffStream).scroll_by(Vector2(0.0, by))
	else:
		diff.set_scroll_offset(diff.scroll_offset() + by)


## How long a file's diff may take to load before its lines are shown in
## File history instead (ms).
const LINE_JUMP_MSEC: int = 3000


## Brings view `which`'s diff back to Line history's lines, selecting their
## commit and file again; where the view has them no more, File history
## shows them.
func _go_to_lines(which: View) -> void:
	var tab: LineHistoryTab = line_history_tab(which)
	if tab == null or not bool(tab.info().get("open", false)):
		return
	var target: Dictionary = tab.opened_on()
	var info: Dictionary = tab.info()
	var line: int = int(info["from"])
	var source: String = String(info["source"])
	var version: String = "working" if source.is_empty() or source.begins_with(":") else source
	if which == View.FILE:
		_blame_lines(version, line - 1, target)
		return
	_line_jump += 1
	var jump: int = _line_jump
	var path: String = String(target["path"])
	var old_side: bool = bool(target.get("old_side", false)) and not source.is_empty()
	var there: bool = false
	match which:
		View.CHANGES:
			there = _changes.current_path() == path or _changes.reveal_path(path)
		View.SHELVES:
			there = _changes.selected_shelf_file() == path or _select_file(_changes.shelf_files(), path)
		View.COMPARE:
			there = _compare.current_file() == path or _select_file(_compare.file_list(), path)
		View.HISTORY:
			var commit: String = String(target.get("shown_commit", ""))
			if _history.details().commit_oid() != commit:
				_history.reveal_commit(commit, String(target["start"]).is_empty(), path)
				there = true
			else:
				there = _history.details().shown_file() == path or _select_file(_history.details().files(), path)
		View.SEARCH:
			there = _search.target_path() == path
		View.FILES:
			# Another version shows now: its lines are not these.
			if _files.history_start() == String(target["start"]):
				_files.open_file(path, false)
				there = true
	var until: int = Time.get_ticks_msec() + LINE_JUMP_MSEC
	while there and Time.get_ticks_msec() < until:
		if show_diff_line(which, path, line, old_side):
			return
		await get_tree().process_frame
		if jump != _line_jump or view != which:
			return
	_blame_lines(version, line - 1, target)


## Changes on file `path`, at the change on line `line` (from 1) of its
## text, in the commit group view that shows it; on the file alone when
## `line` is 0 or the diff doesn't show in time.
func show_changes_of(path: String, line: int = 0) -> void:
	show_view(View.CHANGES)
	_line_jump += 1
	var jump: int = _line_jump
	if line > 0:
		_changes.show_line_view(path, line)
	if not _changes.reveal_path(path) or line <= 0:
		return
	var until: int = Time.get_ticks_msec() + LINE_JUMP_MSEC
	while Time.get_ticks_msec() < until:
		await get_tree().process_frame
		if jump != _line_jump or view != View.CHANGES or _changes.current_path() != path:
			return
		if _changes.show_line_view(path, line) and show_diff_line(View.CHANGES, path, line, false):
			return


static func _select_file(files: FoldingFileList, path: String) -> bool:
	var row: int = files.shown_row_of(path)
	if row < 0:
		return false
	files.select_only(row)
	files.scroll_to_row(row)
	return true


## Whether the diffs on screen are cards of All files mode.
func shows_cards() -> bool:
	match view:
		View.CHANGES, View.SHELVES:
			return _changes.shown_stream() != null
		View.HISTORY:
			return _history.details().all_files()
		View.COMPARE:
			return _compare.all_files()
	return false


## Puts the keyboard back in the panel under the view's diff, on `content`
## while it is open there.
func focus_panel(content: StringName) -> void:
	if _panels.has(view) and _panels[view].open_contents().has(content):
		_panels[view].show_content(content, true)


## The content of the panel under the view's diff that has the keyboard, or &"".
func focused_panel() -> StringName:
	return _panels[view].current() if _panels.has(view) and _panels[view].holds_focus() else &""


## Puts the caret of view `which`'s diff on line `line` of `path` (of the
## old side with `old_side`), in the middle of the view; false while the
## diff does not show that file.
func show_diff_line(which: View, path: String, line: int, old_side: bool) -> bool:
	if which == View.SEARCH:
		if _search.preview().row_count() == 0:
			return false
		_search.preview().go_to_line(line - 1)
		return true
	var stream: DiffStream = null
	match which:
		View.CHANGES, View.SHELVES:
			stream = _changes.shown_stream()
		View.HISTORY:
			stream = _history.details().stream() if _history.details().all_files() else null
		View.COMPARE:
			stream = _compare.stream() if _compare.all_files() else null
	if stream != null:
		var file: int = stream.file_of_path(path)
		if file < 0:
			return false
		stream.when_card_ready(file, func() -> void:
			var panel: DiffPanel = stream.panel_of_file(file)
			if panel == null:
				return
			var at: int = row_of_line(panel.view(), line, old_side)
			stream.center_card_row(file, at)
			_panel_diffs[which] = weakref(panel.view())
			panel.view().select_only(at)
			panel.view().grab_focus())
		return true
	var diff: DiffView = focused_diff()
	var shown: DiffPanel = DiffPanel.of(diff)
	if shown == null or shown.shown_path() != path or not diff.is_visible_in_tree() or diff.row_count() == 0:
		return false
	var row: int = row_of_line(diff, line, old_side)
	diff.select_only(row)
	diff.set_scroll_offset(row * diff.row_height() - (diff.size.y - diff.row_height()) / 2.0)
	diff.grab_focus()
	return true


## The row of line `line` in `diff`, else of the next line it shows (the
## line is in a closed gap): the numbers of a side only grow.
static func row_of_line(diff: DiffView, line: int, old_side: bool) -> int:
	var side: String = "old" if old_side else "new"
	var low: int = 0
	var high: int = diff.row_count()
	while low < high:
		var middle: int = (low + high) >> 1
		# Headers and the other side's lines have no number: the next that has.
		var at: int = middle
		while at < high and side_line(diff.row_data(at), side) == 0:
			at += 1
		if at < high and side_line(diff.row_data(at), side) < line:
			low = at + 1
		else:
			high = middle
	while low < diff.row_count() - 1 and side_line(diff.row_data(low), side) == 0:
		low += 1
	return mini(low, diff.row_count() - 1)


## A row's line number on `side`; side by side, the old side is the left.
static func side_line(data: Dictionary, side: String) -> int:
	if data.has("left") or data.has("right"):
		data = data.get("left" if side == "old" else "right", {})
	return int(data.get(side, 0))


## The diff the current view has in focus (Changes' diff or focused card,
## History's, Compare's, the blame, Search's preview), or null.
func focused_diff() -> DiffView:
	match view:
		View.CHANGES:
			var panel: DiffPanel = _changes.shown_diff_panel()
			return panel.view() if panel != null else null
		View.FILE:
			return _file_view.blame_view()
		View.HISTORY:
			return _history.details().shown_view()
		View.COMPARE:
			return _compare.shown_view()
		View.SHELVES:
			var shelf: DiffPanel = _changes.shown_diff_panel()
			return shelf.view() if shelf != null else null
		View.SEARCH:
			return _search.preview()
		View.FILES:
			return _files.panel().view()
	return null


## Shows commit `oid` in History, selected and revealed. `in_head`: the
## current branch has it; otherwise History lists all branches when its
## scope does not have the commit. `file` (a path in the commit) is the file
## its details select ("" for the first).
func show_in_history(oid: String, in_head: bool, file: String = "") -> void:
	if session == null or oid.is_empty():
		return
	steps.run(func() -> void:
		show_view(View.HISTORY)
		_history.reveal_commit(oid, in_head, file))


## Shows History listing only the commits that touched `path` (a file, or
## a folder ending in `/`).
func show_folder_history(path: String) -> void:
	if session == null:
		return
	steps.run(func() -> void:
		show_view(View.HISTORY)
		_history.show_folder(path))


## Shows History with its field ready for a file or folder (History of…).
func ask_folder_history() -> void:
	if session == null:
		return
	show_view(View.HISTORY)
	_history.focus_path_entry()


## Shows History with the kinds of search filter open under its field.
func ask_history_filter() -> void:
	if session == null:
		return
	show_view(View.HISTORY)
	_history.open_filter_menu()


func changes() -> ChangesView:
	return _changes


func ops() -> RepoOps:
	return _ops


func branch_button() -> BigButton:
	return _branch_button


func sync_button() -> BigButton:
	return _sync_button


## The bar with the view tabs, Branch and Sync.
func header_bar() -> PanelContainer:
	return _header_bar


## Fits the header bar's padding to what is above it: the worktree strip, or
## the tabs while the strip is hidden.
func set_under_strip(under: bool) -> void:
	_header_bar.theme_type_variation = &"ViewBar" if under else &"ViewBarAlone"


## Shows the New worktree icon before the branch button (the repository tab
## does while its worktree strip is hidden).
func set_new_worktree_shown(shown: bool) -> void:
	_new_worktree_button.visible = shown
	_update_new_worktree_tooltip()


## The icon names its action in full ("New worktree…"; menus say "New…"
## under Worktree) with its shortcut.
func _update_new_worktree_tooltip() -> void:
	var action: ActionRegistry.Action = Actions.get_action(&"task.new")
	if action != null:
		_new_worktree_button.tooltip_text = TooltipCard.text_for(action.label, Actions.shortcut_text(&"task.new"),
				PackedStringArray())


func new_worktree_button() -> Button:
	return _new_worktree_button


## The number of changes on the Changes button.
func changes_badge() -> CountBadge:
	return _changes_badge


func shelves_button() -> Button:
	return _shelves_button


func branch_popover() -> BranchPopover:
	return _popover


func banner() -> Control:
	return _banner


func overlay() -> Control:
	return _overlay


func has_error() -> bool:
	return _error_panel.visible


## Opens the branch list under the Branch button.
func open_branches() -> void:
	if session != null and session.is_ready():
		_popover.open_below(_branch_button)


## Opens the branch list to pick the branch `branch` goes on (Stack on…):
## neither it nor the branches stacked on it.
func open_stack_picker(branch: String) -> void:
	if session == null or not session.is_ready():
		return
	var above: PackedStringArray = PackedStringArray()
	var info: Dictionary = session.stack_info(branch)
	for member: String in info.get("members", PackedStringArray()) as PackedStringArray:
		var chain: Array = session.stack_info(member).get("chain", [])
		var names: Array = chain.map(func(m: Dictionary) -> String: return String(m["branch"]))
		if names.find(branch) >= 0 and names.find(branch) < names.find(member):
			above.append(member)
	_popover.open_to_stack_on(_branch_button, branch, above)


## Opens the branch list to pick a branch to merge into the current one.
func open_merge_picker() -> void:
	if session != null and session.is_ready():
		_popover.open_below(_branch_button, true)


## The banner's Continue: the commit box commits a merge or cherry-pick
## (with its message); anything else continues as git does.
func continue_operation() -> void:
	var mode: String = session.commit_mode()
	var box: CommitBox = _changes.commit_box()
	if mode in ["merge", "cherry_pick"] and box.can_commit():
		box.commit(Actions.origin())
		return
	_ops.continue_operation(box.summary(), box.body())


## Shows the Changes view at the first unresolved conflict.
func open_resolver() -> void:
	show_view(View.CHANGES)
	_changes.open_first_conflict()


func continue_button() -> Button:
	return _continue_button


func skip_button() -> Button:
	return _skip_button


func resolver_button() -> Button:
	return _resolver_button


func banner_text() -> String:
	if not _banner.visible:
		return ""
	var parts: PackedStringArray = PackedStringArray()
	for label: Label in [_banner_label, _banner_step, _banner_subject, _banner_status]:
		if label.visible and not label.text.is_empty():
			parts.append(label.text)
	return " ".join(parts)


func _build_banner_text() -> void:
	_banner_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_banner_text.clip_contents = true
	_banner_text.mouse_filter = Control.MOUSE_FILTER_PASS
	_banner_label.add_sibling(_banner_text)
	_banner_label.reparent(_banner_text)
	_banner_step.theme_type_variation = &"StepPill"
	_banner_step.tooltip_text = "Commit applied / commits to apply"
	_banner_step.mouse_filter = Control.MOUSE_FILTER_PASS
	_banner_subject.theme_type_variation = &"DimLabel"
	_banner_subject.mouse_filter = Control.MOUSE_FILTER_PASS
	for label: Label in [_banner_label, _banner_subject]:
		label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		label.clip_text = true
	for label: Label in [_banner_step, _banner_subject, _banner_status]:
		_banner_text.add_child(label)
	_banner_text.resized.connect(_place_banner_text)


## Places the banner's labels in a row: the subject gives way first, then
## what runs; the step and what is left keep their width.
func _place_banner_text() -> void:
	var labels: Array[Label] = [_banner_label, _banner_step, _banner_subject, _banner_status]
	var widths: Array[float] = []
	var height: float = 0.0
	for label: Label in labels:
		var shown: bool = label.visible and not label.text.is_empty()
		var font: Font = label.get_theme_font(&"font")
		var text_width: float = font.get_string_size(label.text, HORIZONTAL_ALIGNMENT_LEFT, -1,
				label.get_theme_font_size(&"font_size")).x
		widths.append(ceilf(text_width + label.get_theme_stylebox(&"normal").get_minimum_size().x) if shown else 0.0)
		height = maxf(height, label.get_combined_minimum_size().y)
	var gap: float = float(_banner_label.get_parent().get_parent().get_theme_constant(&"separation", &"HBoxContainer"))
	var used: float = 0.0
	for width: float in widths:
		used += width + (gap if width > 0.0 else 0.0)
	var excess: float = maxf(0.0, used - gap - _banner_text.size.x)
	for i: int in [2, 0]:
		var cut: float = minf(excess, widths[i])
		widths[i] -= cut
		excess -= cut
	_banner_text.custom_minimum_size.y = height
	var x: float = 0.0
	for i: int in labels.size():
		var label_height: float = labels[i].get_combined_minimum_size().y
		labels[i].position = Vector2(x, (maxf(height, _banner_text.size.y) - label_height) / 2.0)
		labels[i].size = Vector2(widths[i], label_height)
		if widths[i] > 0.0:
			x += widths[i] + gap


## The banner while a Restack waits on this worktree's rebase:
## `["Restacking: rebasing feat-b onto feat-a", "feat-c follows after
## Continue"]` (the second "" when nothing follows), else empty.
func _restack_banner() -> PackedStringArray:
	var paused: Dictionary = session.restack_paused()
	if paused.is_empty() or not Paths.same(String(paused["worktree"]), worktree_path()):
		return PackedStringArray()
	var text: String = tr("Restacking: rebasing %s onto %s") % [String(paused["branch"]), String(paused["onto"])]
	var remaining: PackedStringArray = paused.get("remaining", PackedStringArray())
	var follows: String = ""
	if remaining.size() == 1:
		follows = tr("%s follows after Continue") % remaining[0]
	elif remaining.size() > 1:
		follows = tr("%s follow after Continue") % ", ".join(remaining)
	return PackedStringArray([text, follows])


## Changes, at the first conflicted file (a Restack stopped here).
func show_conflicts() -> void:
	show_view(View.CHANGES)
	_changes.open_first_conflict()


# --- Context menus --------------------------------------------------------------

## The ref the user is acting on: the open context menu's, or empty.
func ref_target() -> Dictionary:
	return _menu_ref if _menu_active else {}


## The commit the user is acting on (`{hash, subject}`): the context menu's,
## or the history's cursor while the history shows.
func commit_target() -> Dictionary:
	if _menu_active:
		return _menu_commit
	return _history.selected_commit() if view == View.HISTORY else {}


## Shows the menu of `ref` (a branch, remote branch, tag or worktree) at a
## screen position. It has no title: it opens on the label, chip or row that
## names the ref.
func show_ref_menu(ref: Dictionary, at_position: Vector2) -> void:
	_menu_ref = ref
	_menu_commit = {}
	var entries: Array = Menus.ref(String(ref["type"]))
	if String(ref["type"]) == "worktree":
		entries = Menus.worktree(_branch_scope(String(ref.get("branch", ""))), bool(ref.get("finished", false)))
	show_menu(entries, at_position)


## Sets the menus' target to local branch `branch` around a call (see
## `ActionMenu.scope`): a worktree's Branch ▸. Invalid when it is not a
## branch here (detached, or not read yet).
func _branch_scope(branch: String) -> Callable:
	var target: Dictionary = branch_ref(branch)
	if target.is_empty():
		return Callable()
	return func(body: Callable) -> Variant:
		var before: Dictionary = _menu_ref
		_menu_ref = target
		var result: Variant = body.call()
		_menu_ref = before
		return result


## Sets the menus' target to `ref` around a call (see `ActionMenu.scope`):
## the menu of a row in a window of its own (Repository → Tags…), which stays
## open while its actions run.
func ref_scope(ref: Dictionary) -> Callable:
	return func(body: Callable) -> Variant:
		var before: Dictionary = _menu_ref
		var before_commit: Dictionary = _menu_commit
		var was_active: bool = _menu_active
		_menu_ref = ref
		_menu_commit = {}
		_menu_active = true
		var result: Variant = body.call()
		_menu_ref = before
		_menu_commit = before_commit
		_menu_active = was_active
		return result


## Local branch `branch` (short name) as a menu target, or {}.
func branch_ref(branch: String) -> Dictionary:
	if branch.is_empty():
		return {}
	for candidate: Dictionary in session.branch_refs():
		if String(candidate["kind"]) == "branch" and String(candidate["short_name"]) == branch:
			return _ref_of(candidate, "branch")
	return {}


func _ref_of(candidate: Dictionary, type: String) -> Dictionary:
	return {"type": type, "name": String(candidate["name"]), "short": String(candidate["short_name"]),
		"commit": String(candidate["commit"]), "is_head": bool(candidate["is_head"]),
		"upstream": String(candidate["upstream"]), "worktree": String(candidate["worktree"])}


## The stack bar.
func stack_bar() -> StackBar:
	return _stack_bar


## A stack bar chip: its branch's menu (the base's too).
func _on_stack_branch_menu(branch: String, at_position: Vector2) -> void:
	var ref: Dictionary = branch_ref(branch)
	if not ref.is_empty():
		show_ref_menu(ref, at_position)


## The `+N` chip: one submenu per other branch at the fork, with its menu.
func _on_stack_fork_menu(branches: PackedStringArray, at_position: Vector2) -> void:
	_menu_ref = {}
	_menu_commit = {}
	var entries: Array = []
	for branch: String in branches:
		var scope: Callable = _branch_scope(branch)
		if scope.is_valid():
			entries.append(ActionMenu.scoped(branch, Menus.ref("branch"), scope, &"GitBranch"))
	show_menu(entries, at_position)


## Shows `ref`'s menu over `host`, a popup list (such as the worktree list)
## that closes when one of its entries runs.
func show_ref_menu_over(host: Window, ref: Dictionary, at_position: Vector2) -> void:
	_menu.reparent(host)
	_menu_host = host
	show_ref_menu.call_deferred(ref, at_position)


## Shows a context menu of `ids` at a screen position (see `ActionMenu`).
func show_menu(ids: Array, at_position: Vector2) -> void:
	_menu_active = true
	var shown: int = _menu.fill(ids)
	_menu_active = false
	if shown == 0:
		# Nothing to show over a popup list after all.
		_menu_host = null
		if _menu.get_parent() != self:
			_menu.reparent(self)
		return
	_menu.open_at(at_position)


func close_menu() -> void:
	_menu.hide()


func context_menu() -> ActionMenu:
	return _menu


## Labels in the open (or last) context menu, for tests.
func menu_labels() -> PackedStringArray:
	return _menu.labels()


## The action ids in the open (or last) context menu, for tests.
func menu_ids() -> Array[StringName]:
	return _menu.action_ids()


## Runs action `id` from the context menu (for tests).
func press_menu_id(id: StringName) -> bool:
	return _menu.press_id(id)


## Runs the context menu entry labelled `label` (for tests).
func press_menu(label: String) -> bool:
	return _menu.press(label)


func _on_menu_chosen(id: StringName) -> void:
	var host: Window = _menu_host
	_menu_host = null
	if is_instance_valid(host) and host.visible:
		host.hide()
	_menu_active = true
	Actions.run_action(id)
	_menu_active = false


## What drops in History's list run (deferred: a dialog opened while the
## drop is handled would get the drag's release).
func _connect_drag(drag: HistoryDrag) -> void:
	drag.block = func() -> String:
		if session == null or not session.operation().is_empty():
			return tr("Finish the operation in progress first")
		return tr("Wait for the running operation") if feedback != null and feedback.is_busy(session) else ""
	drag.arrange_dropped.connect(_on_arrange_dropped, CONNECT_DEFERRED)
	drag.pick_dropped.connect(_on_pick_dropped, CONNECT_DEFERRED)
	drag.merge_dropped.connect(_on_merge_dropped, CONNECT_DEFERRED)


func _on_arrange_dropped(commits: Array[Dictionary], place: String, target: Dictionary) -> void:
	_ops.arrange_commits(commits, place, target)


func _on_pick_dropped(commits: Array[Dictionary], onto: Dictionary) -> void:
	_run_on(onto, func(there: RepoOps) -> void: there.pick_commits(commits))


func _on_merge_dropped(source: Dictionary, onto: Dictionary) -> void:
	_run_on(onto, func(there: RepoOps) -> void:
		there.merge_into_current(String(source["name"]), String(source["short"])))


## Runs `run(ops)` with `onto` (`HistoryDrag.Drop.onto`) checked out: here,
## switching first when needed, or in the worktree that has it.
func _run_on(onto: Dictionary, run: Callable) -> void:
	var path: String = String(onto["worktree"])
	if bool(onto["is_head"]) or path.is_empty():
		_ops.on_branch(String(onto["short"]), run.bind(_ops))
	else:
		worktree_run_requested.emit(path, String(onto["short"]), run)


func _on_commit_menu(at_position: Vector2) -> void:
	_menu_ref = {}
	_menu_commit = _history.selected_commit()
	show_menu(Menus.commit(), at_position)


## A ref chip's menu, over the popup `over` (a refs popover) when given.
func _on_label_menu(label: Dictionary, at_position: Vector2, over: Window) -> void:
	var kind: String = String(label["kind"])
	var ref: Dictionary = {}
	for candidate: Dictionary in session.branch_refs():
		if String(candidate["name"]) == String(label["name"]):
			ref = _ref_of(candidate, "branch" if kind == "branch" else "remote")
	if kind == "tag":
		for tag: Dictionary in session.tags():
			if String(tag["name"]) == String(label["short"]):
				ref = {"type": "tag", "name": String(label["name"]), "short": String(tag["name"]),
					"commit": String(tag["commit"]), "is_head": false, "upstream": ""}
	if ref.is_empty():
		if over != null:
			over.hide()
		_on_commit_menu(at_position)
		return
	if over != null:
		show_ref_menu_over(over, ref, at_position)
	else:
		show_ref_menu(ref, at_position)


## A branch from the list: switch to it, or show the worktree that has it.
## Delete in the branch list: the branch's (or remote branch's) delete, when
## it can run.
func _on_branch_delete_key(ref: Dictionary) -> void:
	var id: StringName = &"branch.delete" if String(ref["type"]) == "branch" else &"branch.delete_remote"
	_menu_ref = ref
	_menu_commit = {}
	_menu_active = true
	if Actions.is_enabled(id):
		_popover.hide()
		Actions.run_action(id)
	_menu_active = false


func _on_branch_chosen(ref: Dictionary) -> void:
	var worktree: String = String(ref.get("worktree", ""))
	if not worktree.is_empty():
		worktree_open_requested.emit(worktree)
	elif String(ref["type"]) == "remote":
		_ops.checkout_remote(String(ref["name"]))
	elif not bool(ref["is_head"]):
		_ops.checkout_branch(String(ref["short"]))


## Alt+Enter in the branch list: a branch checked out in another worktree
## shows there; any other but the current one opens in a new worktree.
func _on_branch_new_worktree(ref: Dictionary) -> void:
	var worktree: String = String(ref.get("worktree", ""))
	if not worktree.is_empty():
		worktree_open_requested.emit(worktree)
	elif not bool(ref.get("is_head", false)):
		_ops.open_in_new_worktree(ref, _branch_button)


## The Sync ▾ menu: one short item per outcome with its shortcut, and what
## it does to which branch in the tooltip. While a job runs: Cancel.
func _open_sync_menu() -> void:
	_sync_menu.label_overrides = {&"sync.cancel": tr("Cancel")}
	if _ops.sync_state() == "publish":
		_sync_menu.label_overrides[&"sync.push"] = tr("Publish branch")
	var ids: Array = [&"sync.cancel"]
	if not _sync_button.is_busy():
		ids = SYNC_MENU
	_sync_menu.fill(ids)
	var rect: Rect2 = _sync_button.get_global_rect()
	var below: Vector2 = (rect.position + Vector2(0.0, rect.size.y)) * get_window().content_scale_factor
	_sync_menu.open_at(Vector2(get_window().position) + below)


## What a Sync menu item does, with the branch and remote names.
func _sync_explanation(id: StringName) -> String:
	var branch: String = session.current_branch()
	var remote: String = session.default_remote()
	var upstream: String = _ops.upstream_name()
	var ahead: int = int(session.badge().get("ahead", 0))
	match id:
		&"sync.fetch":
			return tr("New commits from %s; files untouched") % remote
		&"sync.pull_merge":
			return tr("Merge %s into %s") % [upstream, branch]
		&"sync.pull_rebase":
			return tr("Replay your commits on %s") % upstream
		&"sync.push":
			if upstream.is_empty():
				return tr("Push %s to %s and track it") % [branch, remote]
			if ahead == 1:
				return tr("1 commit to %s") % upstream
			return tr("%d commits to %s") % [ahead, upstream]
		&"sync.force_push":
			return tr("Replace %s with your %s; refused if it has unfetched commits") % [
					upstream if not upstream.is_empty() else remote, branch]
		&"sync.create_pr":
			var pr: Dictionary = session.pull_request(branch, "")
			if not pr.is_empty():
				return tr("%s into %s") % [branch, String(pr["base"])]
		&"sync.compare_versions":
			var sides: Dictionary = _ops.versions_sides()
			if not sides.is_empty():
				return tr("%s → %s, commit by commit") % [String(sides["old"]), String(sides["new"])]
		&"sync.cancel":
			return tr("Stop the running git command")
	return ""


# --- Views ----------------------------------------------------------------------

## Switches the panes and focuses them (the changes view focuses its files).
## In the shown worktree it also becomes the shared view. Leaving History
## with an inline reword not saved asks about it first.
func show_view(which: View) -> void:
	if _asks_to_leave(which, show_view.bind(which)):
		return
	_has_wanted = false
	steps.run(func() -> void:
		if not is_shown(which):
			_open_tab(which)
		_apply_view(which)
		if is_visible_in_tree():
			shared_view = view
			Core.set_last_view(VIEW_IDS[view])
		save_views()
		focus_view())


## Opens Shelves with shelf `oid` selected.
func show_shelf(oid: String) -> void:
	_changes.shelf_band().show_shelf(oid)
	show_view(View.SHELVES)


## Whether going to view `which` has to ask first about History's inline
## reword: then `proceed` runs once that is settled (Cancel
## leaves all as it is).
func _asks_to_leave(which: View, proceed: Callable) -> bool:
	if which == view or view != View.HISTORY or not _history.reword_dirty():
		return false
	_history.leave_reword(proceed, func() -> void: _apply_view(view))
	return true


## The action of the switch's button at `index` among the shown ones
## (0 first), or &"": what Alt+1 … Alt+5 run.
func view_action_at(index: int) -> StringName:
	var shown: Array[View] = shown_views()
	return _buttons_action(shown[index]) if index >= 0 and index < shown.size() else &""


## Where the button of view action `action` is among the shown ones (0
## first), or -1 while it is hidden.
func view_position(action: StringName) -> int:
	var shown: Array[View] = shown_views()
	for i: int in shown.size():
		if _buttons_action(shown[i]) == action:
			return i
	return -1


func _buttons_action(which: View) -> StringName:
	return _switch_actions[_buttons[which]]


func _update_switch_tooltips() -> void:
	for button: Button in _switch_actions:
		button.tooltip_text = Actions.tooltip(_switch_actions[button])
	_manage_button.tooltip_text = Actions.tooltip(&"view.manage")
	_update_new_worktree_tooltip()


## Shows the next (`step` 1) or previous (-1) view in the switch's order,
## skipping the views whose buttons are hidden.
func cycle_view(step: int) -> void:
	var order: Array[View] = shown_views()
	var at: int = order.find(view)
	if order.size() < 2 or at < 0:
		return
	show_view(order[posmod(at + step, order.size())])
	_focus_history_search()


## Shows History (its action: the palette, a shortcut, Alt+N or the switch's
## button). From the keyboard its search field takes the focus, ready for a
## hash, a branch or a tag; a click keeps the list focused.
func show_history() -> void:
	show_view(View.HISTORY)
	if not Actions.by_pointer():
		_focus_history_search()


func _focus_history_search() -> void:
	if view == View.HISTORY and is_visible_in_tree():
		_history.focus_search()


## Whether History's details hold an inline reword not saved yet.
func reword_dirty() -> bool:
	return _history != null and _history.reword_dirty()


## Runs `proceed` now without one, else once it is reworded or dropped
## (Reword / Discard / Cancel); Cancel runs `cancelled`.
func leave_reword(proceed: Callable, cancelled: Callable = Callable()) -> void:
	if reword_dirty():
		_history.leave_reword(proceed, cancelled)
	else:
		proceed.call()


## The worktree's unsaved edits and the questions about them.
func unsaved() -> UnsavedEdits:
	return _changes.unsaved()


## The file typing goes to in the view shown, or "".
func typed_path() -> String:
	match view:
		View.CHANGES:
			return _changes.typed_path()
		View.SEARCH:
			return _search.typed_path()
		View.FILES:
			return _files.typed_path()
	return ""


# --- View switch layout ----------------------------------------------------------

## Every view in the switch's order (pinned or not).
static func view_order() -> Array[View]:
	_read_layout()
	return _order.duplicate()


## The pinned views, in the switch's order: never empty.
static func pinned_views() -> Array[View]:
	_read_layout()
	return _pinned.duplicate()


static func is_pinned(which: View) -> bool:
	_read_layout()
	return which in _pinned


## Saves a new layout (`order` every view, `pinned` among them; normalised
## by the core) and applies it to every worktree view.
static func set_layout(order: Array[View], pinned: Array[View]) -> void:
	var ids: PackedStringArray = PackedStringArray()
	for each: View in order:
		ids.append(VIEW_IDS[each])
	var pins: PackedStringArray = PackedStringArray()
	for each: View in pinned:
		pins.append(VIEW_IDS[each])
	_take_layout(Core.set_view_layout(ids, pins))
	var tree: SceneTree = Engine.get_main_loop() as SceneTree
	if tree != null:
		tree.call_group(GROUP, &"_apply_layout")


## Reads the saved layout again (smoke tests start each test from the config).
static func reload_layout() -> void:
	_order.clear()
	_pinned.clear()
	_started = false


## The view the app starts on: the one saved last (a worktree that does not
## show it, its views restored, shows its first pinned view), else the first
## pinned view.
static func start_view() -> View:
	var last: String = Core.last_view()
	for each: View in VIEW_IDS:
		if VIEW_IDS[each] == last:
			return each
	return pinned_views()[0]


static func _read_layout() -> void:
	if _order.is_empty():
		_take_layout(Core.view_layout())


static func _take_layout(layout: Dictionary) -> void:
	_order.clear()
	_pinned.clear()
	var by_id: Dictionary[String, View] = {}
	for each: View in VIEW_IDS:
		by_id[VIEW_IDS[each]] = each
	for id: String in layout.get("order", PackedStringArray()):
		if by_id.has(id):
			_order.append(by_id[id])
	for each: View in VIEW_IDS:
		if each not in _order:
			_order.append(each)
	for id: String in layout.get("pinned", PackedStringArray()):
		if by_id.has(id):
			_pinned.append(by_id[id])
	if _pinned.is_empty():
		_pinned.append(View.CHANGES)
		_pinned.append(View.HISTORY)


## Whether view `which` is in the switch here: pinned, or open on demand.
func is_shown(which: View) -> bool:
	return is_pinned(which) or _opened.get(which, false)


## The views in the switch now, in its order: the pinned ones, then those
## open on demand.
func shown_views() -> Array[View]:
	var shown: Array[View] = pinned_views()
	for each: View in view_order():
		if each not in shown and _opened.get(each, false):
			shown.append(each)
	return shown


## Puts on-demand view `which` in the switch (if it is not there) without
## showing it; it remembers the view shown now, to return to on close.
func _open_tab(which: View) -> void:
	if view != which:
		_tabs[which].opened_from = view
	if is_shown(which):
		return
	_opened[which] = true
	_arrange_switch()
	save_views()


## Closes view `which` (its × or Close): Compare, File history, Search and Files
## end what they show (pinned, they stay with their empty state); another
## view opened on demand leaves the switch.
func close_view(which: View) -> void:
	steps.run(_close_view.bind(which))


func _close_view(which: View) -> void:
	match which:
		View.COMPARE:
			_compare.close()
		View.FILE:
			_file_view.close()
		View.SEARCH:
			_search.close()
		View.FILES:
			_files.close()
		_:
			if not is_pinned(which):
				_close_tab(which)


## Takes on-demand view `which` out of the switch; shown, the view it was
## opened from shows (else the first pinned one).
func _close_tab(which: View) -> void:
	if not _opened.get(which, false):
		return
	_opened[which] = false
	_arrange_switch()
	save_views()
	if view == which:
		var back: View = _tabs[which].opened_from as View
		show_view(back if back != which and is_shown(back) else pinned_views()[0])


## Whether the current view can close: one opened on demand, or a pinned
## Compare, File history, Search or Files with something open.
func can_close_view() -> bool:
	if not is_pinned(view):
		return true
	match view:
		View.COMPARE:
			return _compare.has_comparison()
		View.FILE:
			return _file_view.has_history()
		View.SEARCH:
			return _search.is_open()
		View.FILES:
			return _files.has_content()
	return false


## Pins the current view, or unpins it (unless it is the last pinned one).
func toggle_pin() -> void:
	var pinned: Array[View] = pinned_views()
	if view in pinned:
		if pinned.size() < 2:
			return
		pinned.erase(view)
		_opened[view] = true
	else:
		pinned.append(view)
	set_layout(view_order(), pinned)


## Orders the switch's buttons (the pinned views, then those open on demand),
## shows the shown ones and gives the on-demand ones their ×.
func _arrange_switch() -> void:
	var at: int = 0
	for each: View in shown_views():
		_switch.move_child(_buttons[each], at)
		at += 1
	for each: View in view_order():
		if not is_shown(each):
			_switch.move_child(_buttons[each], at)
			at += 1
	for each: View in _buttons:
		_buttons[each].visible = is_shown(each)
		_tabs[each].set_closable(not is_pinned(each))
	_switch.move_child(_manage_button, -1)
	_update_switch_tooltips()
	_queue_fit_switch()
	if _views_popover != null and _views_popover.visible:
		_fill_views_popover()


## The layout changed (`set_layout`): a view unpinned while shown stays open.
func _apply_layout() -> void:
	for each: View in _buttons:
		if each == view and not is_pinned(each):
			_opened[each] = true
	_arrange_switch()
	if not is_shown(view):
		_apply_view(view)


## A tab dragged along the switch: its view.
func _switch_drag_data(_at: Vector2, which: View) -> Variant:
	var preview: Button = _buttons[which].duplicate(0) as Button
	preview.modulate.a = 0.8
	_buttons[which].set_drag_preview(preview)
	return {"view_tab": which, "from": get_instance_id()}


## A tab may drop on another of its group (pinned, or on demand).
func _can_drop_on_tab(_at: Vector2, data: Variant, target: View) -> bool:
	if not (data is Dictionary) or not (data as Dictionary).has("view_tab"):
		return false
	var dragged: View = (data as Dictionary)["view_tab"] as View
	return dragged != target and is_pinned(dragged) == is_pinned(target)


## Moves the dragged tab's view before `target` (after it, past its middle).
func _drop_on_tab(at: Vector2, data: Variant, target: View) -> void:
	var dragged: View = (data as Dictionary)["view_tab"] as View
	var order: Array[View] = view_order()
	order.erase(dragged)
	var index: int = order.find(target)
	if at.x > _buttons[target].size.x / 2.0:
		index += 1
	order.insert(index, dragged)
	set_layout(order, pinned_views())


## Whether view `which`'s tab shows its name now (else its icon only).
func shows_view_name(which: View) -> bool:
	return _named.get(which, true)


func _queue_fit_switch() -> void:
	if not _fit_queued:
		_fit_queued = true
		_fit_switch.call_deferred()


## Names the tabs when the header row fits with them, else shows icons only
## (the current tab keeps its name if that still fits, and alone its ×).
func _fit_switch() -> void:
	_fit_queued = false
	if not is_inside_tree() or not is_node_ready():
		return
	var row: Control = _view_tabs.get_parent() as Control
	var bar: Control = row.get_parent() as Control
	var right: float = minf(get_global_rect().end.x, get_viewport_rect().size.x)
	var margin: float = 0.0
	var panel: StyleBox = bar.get_theme_stylebox(&"panel") if bar is PanelContainer else null
	if panel != null:
		margin = panel.get_margin(SIDE_RIGHT)
	var available: float = right - margin - row.global_position.x
	if available <= 0.0:
		return
	var widths: Dictionary[View, float] = {}
	var named: float = 0.0
	var all: float = 0.0
	# The ×s' widths: those shown now (in the row's width) and every one.
	var closes_shown: float = 0.0
	var closes: float = 0.0
	for each: View in shown_views():
		var room: float = _tabs[each].close_room()
		closes += room
		if not _tabs[each].compact:
			closes_shown += room
		var button: Button = _buttons[each]
		var font: Font = button.get_theme_font(&"font")
		var font_size: int = button.get_theme_font_size(&"font_size")
		widths[each] = font.get_string_size(tr(_labels[each]), HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x \
				+ float(button.get_theme_constant(&"h_separation"))
		all += widths[each]
		if _named.get(each, true):
			named += widths[each]
	# The row without names or ×s.
	var bare: float = row.get_combined_minimum_size().x - named - closes_shown
	var wanted: Dictionary[View, bool] = {}
	var fits: bool = bare + all + closes <= available
	for each: View in _buttons:
		wanted[each] = fits
	if not fits and widths.has(view) and bare + widths[view] + _tabs[view].close_room() <= available:
		wanted[view] = true
	for each: View in _buttons:
		if wanted[each] != _named.get(each, true):
			_named[each] = wanted[each]
			_buttons[each].text = _labels[each] if wanted[each] else ""
		# Narrow, only the current tab keeps its ×.
		_tabs[each].set_compact(not fits and each != view)


# --- Views popover (⋯) ---------------------------------------------------------

func manage_button() -> Button:
	return _manage_button


## View `which`'s tab (its button and ×).
func view_tab(which: View) -> ClosableViewTab:
	return _tabs[which]


func views_popover() -> ViewsPopover:
	return _views_popover


## Opens the ⋯ popover under its button: every view to open, order and pin.
func open_views_popover() -> void:
	if _views_popover == null:
		_views_popover = ViewsPopover.new()
		add_child(_views_popover)
		_views_popover.open_requested.connect(func(which: int) -> void:
			_views_popover.hide()
			show_view(which as View))
		_views_popover.eye_toggled.connect(func(which: int, on: bool) -> void:
			if on:
				_open_tab(which as View)
			else:
				close_view(which as View))
		_views_popover.layout_changed.connect(func(order: Array[int], pinned_count: int) -> void:
			var views: Array[View] = []
			for each: int in order:
				views.append(each as View)
			set_layout(views, views.slice(0, pinned_count)))
	_fill_views_popover()
	_views_popover.select(int(view))
	_views_popover.popup_under(_manage_button)


func _fill_views_popover() -> void:
	var rows: Array[Dictionary] = []
	var pinned: Array[View] = pinned_views()
	var order: Array[View] = pinned.duplicate()
	for each: View in view_order():
		if each not in order:
			order.append(each)
	for each: View in order:
		var count: int = 0
		if each == View.CHANGES:
			count = _changes_badge.count
		elif each == View.SHELVES:
			count = _shelves_badge.count
		rows.append({"view": int(each), "label": tr(_labels[each]), "icon": Actions.icon(_buttons_action(each)),
				"count": count, "open": is_shown(each)})
	_views_popover.set_rows(rows, pinned.size())


func _can_show(which: View) -> bool:
	return is_shown(which)


## Shows the shared view (the worktree or tab was just selected), or, until
## this worktree can show it, its fallback.
func show_shared_view() -> void:
	_apply_view(shared_view)
	_wanted = shared_view
	_has_wanted = view != shared_view
	focus_view()


func _apply_view(which: View) -> void:
	if not _can_show(which):
		which = pinned_views()[0]
	view = which
	_history.visible = which == View.HISTORY
	_changes.visible = which == View.CHANGES or which == View.SHELVES
	_compare.visible = which == View.COMPARE
	_file_view.visible = which == View.FILE
	_search.visible = which == View.SEARCH
	_files.visible = which == View.FILES
	_changes.show_shelves_view(which == View.SHELVES)
	# Changes and Shelves share a diff area, with a panel each.
	for each: View in _panels:
		_panels[each].active = each == which or not each in [View.CHANGES, View.SHELVES]
	for each: View in _buttons:
		_buttons[each].set_pressed_no_signal(each == which)
	_queue_fit_switch()
	_stack_bar.allowed = which == View.HISTORY or which == View.CHANGES
	if _sidebar_width > 0:
		_set_sidebar_width(_sidebar_width)
	if session != null:
		_update_banner()
	_restore_shown()


func focus_view() -> void:
	if not is_visible_in_tree():
		return
	if view == View.COMPARE:
		_compare.focus_files()
	elif view == View.FILE:
		_file_view.focus_files()
	elif view == View.SEARCH:
		_search.focus_files()
	elif view == View.FILES:
		_files.focus_files()
	elif view != View.HISTORY:
		_changes.focus_files()
	else:
		_history.commit_list().grab_focus()


## The shared left-pane width, the shelf files' width and the commit
## details' height and files width are saved once for the app, and every tab
## and worktree follows a resize at once.
func _on_split_dragged(pane: SplitContainer) -> void:
	Core.set_repo_ui_state(PANES_KEY, _split_key(pane), pane.split_offset)
	get_tree().call_group(GROUP, &"_restore_widths")


func _set_sidebar_width(width: int) -> void:
	_sidebar_width = width
	for pane: SplitContainer in _sidebar_panes():
		pane.split_offset = width


## The splits whose first part is the shared left pane.
func _sidebar_panes() -> Array[SplitContainer]:
	return [_history, _changes, _compare.files_split(), _file_view.files_split(), _search.files_split(),
		_files.files_split()]


func _split_key(pane: SplitContainer) -> String:
	if pane is PanelContent:
		return "panel_list_width"
	if pane == _changes.shelf_files_split():
		return "shelves_files_width"
	if pane in _sidebar_panes():
		return "sidebar_width"
	if pane in [_history.details(), _compare.details_split(), _file_view.details_split()]:
		return "details_height"
	return "details_files_width"


## Saved sizes, else the theme's defaults (a split's offset is the size of
## its first part).
func _restore_widths() -> void:
	var saved: Dictionary = pane_sizes(_repo_key())
	_set_sidebar_width(int(saved.get("sidebar_width", get_theme_constant(&"default_left_width", &"Panes"))))
	_changes.shelf_files_split().split_offset = int(saved.get("shelves_files_width", get_theme_constant(&"files_width", &"ShelfView")))
	var details: CommitDetails = _history.details()
	details.split_offset = int(saved.get("details_height",
			details.get_theme_constant(&"details_height", CommitDetails.THEME_TYPE)))
	details.files_split().split_offset = int(saved.get("details_files_width",
			details.get_theme_constant(&"files_width", CommitDetails.THEME_TYPE)))
	_compare.details_split().split_offset = details.split_offset
	_file_view.details_split().split_offset = details.split_offset
	_compare.files_diff_split().split_offset = details.files_split().split_offset
	for each: View in _panels:
		_restore_panel_sizes(each, saved)


## The app-wide pane sizes. Before any are saved, they start from the sizes
## once saved for the most recently opened repository that has some (else
## `repo`'s), including the per-view widths of earlier versions. `key` is
## where they are saved (tests use another).
static func pane_sizes(repo: String, key: String = PANES_KEY) -> Dictionary:
	var saved: Dictionary = Core.repo_ui_state(key)
	if not saved.is_empty():
		return saved
	var candidates: Array[String] = []
	for path: String in Core.recent_repos(20):
		candidates.append(path)
	if not repo.is_empty():
		candidates.append(repo)
	for path: String in candidates:
		var old: Dictionary = Core.repo_ui_state(path)
		if not old.has("sidebar_width"):
			for old_name: String in OLD_SIDEBAR_NAMES:
				if old.has(old_name):
					old["sidebar_width"] = old[old_name]
					break
		var found: bool = false
		for pane: String in PANE_NAMES:
			if old.has(pane):
				saved[pane] = int(old[pane])
				Core.set_repo_ui_state(key, pane, int(old[pane]))
				found = true
		if found:
			return saved
	return saved


## Per-repository state is saved under the main worktree's path.
func _repo_key() -> String:
	var main: String = session.main_worktree() if session != null else ""
	return main if not main.is_empty() else worktree_path()


# --- Saved views ----------------------------------------------------------------

## Brings back the views this worktree was left with (`Core.saved_views`):
## the views open on demand, and what `RESTORED_VIEWS` showed, each loaded
## the first time it shows.
func _restore_views() -> void:
	var saved: Dictionary = Core.saved_views(session.repo_path())
	if saved.is_empty():
		return
	_has_saved_views = true
	var open: PackedStringArray = saved.get("open", PackedStringArray())
	var contents: Dictionary = saved.get("views", {})
	for each: View in VIEW_IDS:
		var id: String = VIEW_IDS[each]
		_opened[each] = id in open
		if each in RESTORED_VIEWS and contents.get(id, {}) is Dictionary \
				and not (contents.get(id, {}) as Dictionary).is_empty():
			_pending_restore[each] = contents[id]
	_arrange_switch()
	_apply_view(shared_view)


## Loads what the shown view showed when the worktree was left, once the
## worktree is read.
func _restore_shown() -> void:
	if not _pending_restore.has(view) or session == null or not session.is_ready():
		return
	take_back(view)


## Loads what view `which` was left with, unless it is there already.
func take_back(which: View) -> void:
	if not _pending_restore.has(which):
		return
	var state: Dictionary = _pending_restore[which]
	_pending_restore.erase(which)
	match which:
		View.COMPARE:
			_compare.restore_state(state)
		View.FILE:
			_file_view.restore_state(state)
		View.SEARCH:
			_search.restore_state(state)
		View.FILES:
			_files.restore_state(state)


## Saves the views this worktree is left with (`Core.set_saved_views`): the
## views open on demand and what `RESTORED_VIEWS` show, with what is
## selected in them.
func save_views() -> void:
	# Commit groups a moment from being saved are saved now.
	_changes.group_chips().save_now()
	if session == null:
		return
	var open: PackedStringArray = PackedStringArray()
	for each: View in VIEW_IDS:
		if not is_pinned(each) and _opened.get(each, false):
			open.append(VIEW_IDS[each])
	var contents: Dictionary = {}
	for each: View in RESTORED_VIEWS:
		var state: Dictionary = _pending_restore[each] if _pending_restore.has(each) else _saved_state(each)
		if not state.is_empty():
			contents[VIEW_IDS[each]] = state
	var error: String = Core.set_saved_views(session.repo_path(), {"open": open, "views": contents})
	if not error.is_empty():
		push_warning("Could not save the open views: %s" % error)


## Forgets the views saved for this worktree (its tab or chip closed).
func forget_views() -> void:
	if session == null:
		return
	var error: String = Core.forget_saved_views(session.repo_path())
	if not error.is_empty():
		push_warning("Could not forget the open views: %s" % error)


func _saved_state(which: View) -> Dictionary:
	match which:
		View.COMPARE:
			return _compare.saved_state()
		View.FILE:
			return _file_view.saved_state()
		View.SEARCH:
			return _search.saved_state()
		View.FILES:
			return _files.saved_state()
	return {}


# --- State ----------------------------------------------------------------------

func _on_state() -> void:
	if session == null or not is_node_ready():
		return
	_update_header()
	_update_banner()
	# As the list counts them, files with only unsaved edits included.
	_changes_badge.count = session.change_count() if session.has_status() else int(session.badge().get("changed", 0))
	var shelves: int = session.shelves().size()
	_shelves_badge.count = shelves
	# Shelves opens on its own when the worktree has shelves once read, and
	# on a new shelf; it stays open when the last one goes.
	if session.is_ready() and session.shelves_read():
		if _has_saved_views and _shelf_count < 0:
			# Left open or closed: as it was, until a new shelf.
			_shelf_count = shelves
		if shelves > maxi(_shelf_count, 0):
			_open_tab(View.SHELVES)
		_shelf_count = shelves
	if session.is_ready():
		_restore_shown()
	if _views_popover != null and _views_popover.visible:
		_fill_views_popover()
	if _has_wanted and is_visible_in_tree():
		_apply_view(_wanted)
		_has_wanted = view != _wanted
	state_changed.emit()


func _place_closable_tabs() -> void:
	for tab: ClosableViewTab in _tabs.values():
		tab.place()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_place_closable_tabs.call_deferred()
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_place_closable_tabs.call_deferred()
		_update_switch_tooltips()
		_queue_fit_switch()
		_on_state()
		if _overlay_job >= 0:
			_update_overlay()


## Changes' tab shows whether its list is a tree or flat.
func _on_tree_changed(list: String) -> void:
	if list == "changes":
		_changes_button.icon = Actions.icon(&"view.changes")


func _on_auto_fetch_paused(_paused: bool) -> void:
	if session != null:
		_update_header()


func _update_header() -> void:
	var branch: String = session.current_branch()
	var head: String = String(session.status().get("oid", ""))
	if branch.is_empty():
		branch = tr("Detached at %s") % ShortHash.of(head) if not head.is_empty() else tr("No branch yet")
	_branch_button.show_state(branch, AppTheme.icon(&"GitBranch"), session.is_ready())
	# A long name is cut short on the button: the tooltip has all of it.
	_branch_button.tooltip_text = (branch + "
" if _branch_button.is_clipped() else "") + Actions.tooltip(&"branch.switch")
	var state: String = _ops.sync_state()
	var badge: Dictionary = session.badge()
	var ahead: int = int(badge.get("ahead", 0))
	var behind: int = int(badge.get("behind", 0))
	var caption: String = {
		"publish": tr("Publish branch"),
		"push": tr("Push"),
		"pull": tr("Pull"),
		"sync": tr("Sync"),
		"force_push": tr("Force push"),
		"fetch": tr("Fetch"),
	}[state]
	_sync_button.show_state(caption, AppTheme.icon(SYNC_ICONS[state]), session.is_ready() and session.can_fetch())
	var counted: bool = state in ["publish", "push", "pull", "sync", "force_push"]
	_sync_button.set_counts(ahead if counted else 0, behind if counted else 0)
	# The card: what the button does with its shortcut, then counts and target.
	var upstream: String = _ops.upstream_name()
	var remote: String = session.default_remote()
	var facts: PackedStringArray = PackedStringArray()
	match state:
		"publish":
			facts.append(tr("To %s, set as upstream") % remote)
			if ahead > 0:
				facts.append(tr("1 commit not on any remote") if ahead == 1 else tr("%d commits not on any remote") % ahead)
		"push":
			facts.append(tr("1 commit to %s") % upstream if ahead == 1 else tr("%d commits to %s") % [ahead, upstream])
		"pull":
			facts.append(tr("1 commit from %s") % upstream if behind == 1 else tr("%d commits from %s") % [behind, upstream])
		"sync":
			facts.append(tr("%d to pull, %d to push") % [behind, ahead])
		"force_push":
			facts.append(tr("Replaces 1 rewritten commit on %s") % upstream if behind == 1
					else tr("Replaces %d rewritten commits on %s") % [behind, upstream])
		"fetch":
			facts.append(tr("From %s") % remote)
	var unreachable: Variant = session.unreachable_host()
	if unreachable != null:
		var host: String = String(unreachable)
		facts.append(tr("Can't reach %s") % host if not host.is_empty() else tr("Can't reach the remote"))
	var sign_in: Variant = session.sign_in_host()
	if sign_in != null:
		var host: String = String(sign_in)
		facts.append(tr("Sign in to %s") % host if not host.is_empty() else tr("Sign in to the remote"))
	var seconds: int = session.seconds_since_fetch(remote)
	if seconds >= 0:
		facts.append(tr("Fetched %s") % _ago(seconds))
	if Core.auto_fetch_paused():
		facts.append(tr("Auto-fetch paused · metered connection"))
	if not session.can_fetch() and session.is_ready():
		facts = PackedStringArray([tr("No remote (Repository → Remotes…)")])
	var tooltip: String = TooltipCard.text_for(caption, Actions.shortcut_text(&"sync.sync"), facts)
	_sync_button.tooltip_text = tooltip


## "Merging feature/login into main · 2 files to resolve", "Cherry-picking
## Fix it", "Rebasing topic onto main (2 / 5) Fix it", with the
## subject dimmed and the step as a pill. Red while
## conflicts are left, green ("ready to commit") once all are resolved.
func _update_banner() -> void:
	var operation: String = session.operation()
	_banner.visible = not operation.is_empty()
	if operation.is_empty():
		return
	var info: Dictionary = session.operation_info()
	var doing: String = tr(DOING.get(operation, operation.capitalize()))
	var head: String = String(info.get("head_name", ""))
	var other: String = String(info.get("other_name", ""))
	var oid: String = String(info.get("other_oid", ""))
	var text: String = doing
	match operation:
		"merge":
			var merged: String = other if not other.is_empty() else ShortHash.of(oid)
			text = tr("Merging %s into %s") % [merged, head] if not head.is_empty() else tr("Merging %s") % merged
		"rebase":
			if bool(info.get("interactive", false)):
				text = tr("Editing history of %s") % (head if not head.is_empty() else "HEAD")
			else:
				text = tr("Rebasing %s onto %s") % [head if not head.is_empty() else "HEAD", _onto_name(oid)]
	var restacking: PackedStringArray = _restack_banner() if operation == "rebase" else PackedStringArray()
	if not restacking.is_empty():
		text = restacking[0]
	var total: int = int(info.get("steps", 0)) if operation in ["rebase", "am"] else 0
	_banner_step.visible = total > 0
	_banner_step.text = "%d / %d" % [int(info.get("step", 0)), total] if total > 0 else ""
	var subject: String = ""
	if operation in ["cherry_pick", "revert", "am"]:
		subject = other
	elif operation == "rebase":
		subject = String(info.get("message", "")).strip_edges().get_slice("\n", 0)
	if not restacking.is_empty() and not restacking[1].is_empty():
		subject = restacking[1]
	_banner_subject.text = subject
	_banner_subject.tooltip_text = subject
	var left: int = int(info.get("conflicts", 0))
	var resolved: int = int(info.get("resolved", 0))
	var mode: String = String(info.get("commit_mode", ""))
	var all_resolved: bool = left == 0 and resolved > 0
	var status: String = ""
	if left > 0:
		status = tr("· 1 file to resolve") if left == 1 else tr("· %d files to resolve") % left
	elif all_resolved:
		status = tr("· ready to commit") if mode in ["merge", "cherry_pick"] else tr("· ready to continue")
	_banner_label.text = text
	_banner_label.tooltip_text = text
	_banner_status.text = status
	_place_banner_text.call_deferred()
	_banner.theme_type_variation = &"OperationBannerReady" if all_resolved else &"OperationBanner"
	_banner_icon.texture = AppTheme.tintable_icon(&"StatusSuccess" if all_resolved else &"GitConflict")
	_banner_icon.modulate = _banner.get_theme_color(&"icon_color", _banner.theme_type_variation)
	_skip_button.visible = operation in ["rebase", "am"]
	# Not while the conflict is already open in the Changes view.
	_resolver_button.visible = left > 0 and not (view == View.CHANGES and _changes.is_conflict_shown())
	# A merge or cherry-pick is committed with the commit box: the banner
	# offers it only where that box is not shown.
	var box_commits: bool = mode in ["merge", "cherry_pick"] and view == View.CHANGES
	_continue_button.visible = operation in ["merge", "cherry_pick", "revert", "rebase", "am"] and not box_commits
	var commit_text: String = {"merge": tr("Commit merge"), "revert": tr("Commit revert")}.get(operation, tr("Commit cherry-pick"))
	_continue_button.text = commit_text if mode in ["merge", "cherry_pick"] else tr("Continue")
	_continue_button.icon = AppTheme.icon(&"GitMerge") if mode == "merge" else Actions.icon(&"operation.continue")
	_continue_button.disabled = not Actions.is_enabled(&"operation.continue")
	_continue_button.tooltip_text = Actions.tooltip(&"operation.continue")


## A branch at `oid`, else its short hash.
func _onto_name(oid: String) -> String:
	for ref: Dictionary in session.branch_refs():
		if String(ref["commit"]) == oid and String(ref["kind"]) == "branch":
			return String(ref["short_name"])
	return ShortHash.of(oid)


static func _ago(seconds: int) -> String:
	if seconds < 60:
		return TranslationServer.translate("just now")
	if seconds < 3600:
		return TranslationServer.translate("%d min ago") % floori(seconds / 60.0)
	return TranslationServer.translate("%d h ago") % floori(seconds / 3600.0)


# --- Blocking jobs --------------------------------------------------------------

func _on_job_started(job: int, label: String) -> void:
	if not BLOCKING.has(label):
		return
	_overlay_job = job
	_overlay_doing = BLOCKING[label]
	_overlay_detail = ""
	_update_overlay()
	_overlay_progress.indeterminate = true
	get_tree().create_timer(OVERLAY_DELAY).timeout.connect(func() -> void:
		if _overlay_job == job:
			_overlay.show())


func _on_job_progress(job: int, label: String, percent: int, text: String) -> void:
	if job != _overlay_job:
		return
	_overlay_doing = BLOCKING.get(label, label.capitalize())
	_overlay_detail = text
	_update_overlay()
	_overlay_progress.indeterminate = percent < 0
	_overlay_progress.value = maxf(0.0, float(percent))


func _update_overlay() -> void:
	_overlay_label.text = tr(_overlay_doing) + "…" + ("  " + _overlay_detail if not _overlay_detail.is_empty() else "")


func _on_job_ended(job: int) -> void:
	if job == _overlay_job:
		_overlay_job = -1
		_overlay.hide()


# --- Errors ---------------------------------------------------------------------

func _on_missing() -> void:
	worktree_missing.emit(worktree_path())


## Says the worktree's folder no longer exists (see `worktree_missing`).
func show_missing() -> void:
	_layout.hide()
	_error_panel.show()
	_error_label.text = tr("%s\n\nThis worktree's folder no longer exists.") % worktree_path()
	state_changed.emit()


func _on_open_failed(error: Dictionary) -> void:
	_layout.hide()
	_error_panel.show()
	var untrusted: bool = String(error.get("kind", "")) == "unsafe_repository"
	_trust_button.visible = untrusted
	_trust_button.disabled = false
	if untrusted:
		_error_label.text = "%s\n%s\n\n%s" % [session.repo_path(), tr("Not trusted"), tr(UNTRUSTED_TEXT)]
	else:
		_error_label.text = "%s\n%s\n\n%s" % [
			session.repo_path(),
			tr(String(error.get("title", ""))),
			tr(String(error.get("message", ""))),
		]
	state_changed.emit()


## Whether the tab offers Trust this folder (git refused it for its owner).
func can_trust() -> bool:
	return _error_panel.visible and _trust_button.visible and not _trust_button.disabled


## Trust this folder: adds it to git's `safe.directory`; the session opens
## again once that is done, or a toast says why not.
func trust_folder() -> void:
	if not can_trust():
		return
	var job: int = Core.trust_folder(session.repo_path())
	if job < 0:
		return
	_trust_button.disabled = true
	_trust_job = job


func _on_trust_finished(job: int, _path: String, _label: String, ok: bool, error: Dictionary) -> void:
	if job != _trust_job:
		return
	_trust_job = -1
	_trust_button.disabled = false
	if not ok and feedback != null and feedback.toasts != null:
		feedback.toasts.show_toast(tr("Cannot trust this folder"), String(error.get("message", "")),
			String(error.get("stderr", "")), [], String(error.get("command", "")), int(error.get("run", 0)))


## The session opened after it had failed (its folder trusted since).
func _on_opened() -> void:
	if not _error_panel.visible or not session.open_error().is_empty():
		return
	_error_panel.hide()
	_trust_button.hide()
	_layout.show()
	state_changed.emit()
