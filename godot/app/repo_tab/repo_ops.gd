class_name RepoOps
extends Node
## Sync, branch, tag, remote, commit and worktree operations of one worktree,
## with the dialogs they need (UX.md): names for new branches and tags,
## confirmations for deletes, force pushes and cherry-picks, the switch with
## local changes (bring them along, or leave them on the branch as a shelf),
## shelving, the Sync button's choice, the merge with its preview, finishing
## or aborting an operation, resolving conflicts, undoing a commit, and the
## new-task flow and Clean up. Every job it starts goes to `feedback`, with
## the control that started the flow.

## Something the user should read (an editor that did not start, ...).
signal notice(title: String, message: String)
## A worktree should show (a new task, or the user asked).
signal open_requested(path: String)
## A worktree is about to be removed: close its view, if open.
signal close_requested(path: String)
## The user confirmed deleting worktree `path` (`force` for changes or a
## lock), with `branch` unless empty (and remote branch `remote`, `origin/x`,
## unless empty): run it from another worktree (see `delete_worktree`).
## `keep` (`{name, oid}`, unless empty) keeps a detached worktree's commit
## as a new branch first.
signal delete_requested(path: String, force: bool, branch: String, remote: String, loose: Dictionary, shelve: bool)
## Show shelf on a delete's toast: the Shelves view with shelf `oid` selected.
signal shelf_requested(oid: String)
## Remote `old` was renamed to `new` (Remotes… keeps it selected).
signal remote_renamed(old: String, new: String)
## The user asked to move worktree `from` to folder `to` (`-2`… when taken);
## `undo` takes back the repository's newest move. The tab closes its view
## first and runs `run_worktree_move` from another worktree.
signal move_requested(from: String, to: String, undo: bool)
## Land a worktree as `spec` says (see `run_land`), from another one when its
## folder goes.
signal land_requested(spec: Dictionary)
## Missing worktree `from` was found at `to` (Locate…).
signal worktree_located(from: String, to: String)
## The Changes view should show; with `conflicts`, at the first conflicted file.
signal changes_requested(conflicts: bool)
## The merge dialog's Compare: show the current branch beside `target`.
signal compare_requested(target: String)
## A commit message to offer in the commit box (after a squash merge).
signal message_suggested(summary: String, body: String)
## A Restack stopped on conflicts in worktree `path`: show its resolver.
signal conflicts_requested(path: String)
## A reword made in place finished: commit `oid` is the reworded one.
signal reworded(oid: String)

## Delete toasts' titles by what goes, with the names on rows under them.
const DELETING: Dictionary[String, String] = {"branch": "Deleting branch", "remote branch": "Deleting remote branch",
	"worktree and branch": "Deleting worktree and branch"}
const DELETED: Dictionary[String, String] = {"branch": "Deleted branch", "remote branch": "Deleted remote branch",
	"worktree and branch": "Deleted worktree and branch"}
const RESTORING: Dictionary[String, String] = {"branch": "Restoring branch",
	"remote branch": "Restoring remote branch", "worktree and branch": "Restoring worktree and branch"}
const RESTORED: Dictionary[String, String] = {"branch": "Restored branch",
	"remote branch": "Restored remote branch", "worktree and branch": "Restored worktree and branch"}
const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")
const MERGE_DIALOG: PackedScene = preload("res://app/merge/merge_dialog.tscn")
## The merge dialog's git modes by strategy.
const MERGE_MODES: Dictionary[String, String] = {"merge": "no_ff", "squash": "squash", "ff": "ff_only"}
## Choice in the upstream dialog that removes the upstream.
const NO_UPSTREAM: String = "(none)"
## History edits: the confirmation's title and button, and what the toast
## says while one runs (`%s` is the commit's subject).
const REWRITE_TITLES: Dictionary[String, String] = {
	"reword": "Reword commit", "squash": "Squash down",
	"move_up": "Move commit up", "move_down": "Move commit down", "drop": "Drop commit",
	"fold_in": "Fold in changes", "move": "Move", "squash_into": "Squash commits",
}
const REWRITE_OK: Dictionary[String, String] = {
	"reword": "Reword", "squash": "Squash", "move_up": "Move up", "move_down": "Move down",
	"drop": "Drop", "fold_in": "Fold in", "move": "Move", "squash_into": "Squash",
}
## Their OK when a commit would conflict.
const ARRANGE_ANYWAY: Dictionary[String, String] = {"move": "Move anyway", "squash_into": "Squash anyway"}
## The icon on each rewrite question's OK (the action's, as in menus).
const REWRITE_ICONS: Dictionary[String, StringName] = {
	"reword": &"Rename", "squash": &"GitSquash", "move_up": &"ChevronUp", "move_down": &"ChevronDown",
	"drop": &"Remove", "fold_in": &"GitAmend", "move": &"Swap", "squash_into": &"GitSquash",
}
const REWRITE_DOING: Dictionary[String, String] = {
	"reword": "Rewording %s", "squash": "Squashing %s", "move_up": "Moving %s up",
	"move_down": "Moving %s down", "drop": "Dropping %s", "fold_in": "Folding changes into %s",
	"absorb": "Absorbing %s", "move": "Moving %s", "squash_into": "Squashing %s",
}
## Why a history edit cannot run, by `RepoSession.rewrite_check` reason.
const REWRITE_BLOCKS: Dictionary[String, String] = {
	"no_branch": "No branch checked out",
	"loading": "History still loading",
	"past_merge": "A merge commit follows; edit after it",
	"on_base": "Already on the default branch",
	"too_far": "Too far back to edit",
	"no_parent": "The commit below cannot be edited",
	"at_head": "Already the newest commit",
}
## How long a file coming from an SSH host takes before a toast says so.
const OPEN_TOAST_SECONDS: float = 1.0
## How long a branch switched to may take to show as the current one.
const BRANCH_WAIT_MSEC: int = 10000
## Reset to here's git flags by mode, for the rows' tooltips.
const RESET_FLAGS: Dictionary[String, String] = {
	"keep_staged": "--soft", "keep_changes": "--mixed", "discard": "--hard",
}
## What the worktree delete says of an operation in progress there.
## The command of a worktree setup's errors (core's `SETUP_COMMAND`).
const SETUP_COMMAND: String = "worktree setup"
const OPERATION_FACTS: Dictionary[String, String] = {
	"merge": "merging", "rebase": "rebasing", "cherry_pick": "cherry-picking", "revert": "reverting",
	"bisect": "bisecting", "am": "applying patches",
}

var session: RepoSession = null:
	set = set_session
## Shows the progress and results of the jobs started here (null in tests
## that build ops alone).
var feedback: Feedback = null

var _form: FormDialog = null
## The yes/no questions (see `_question`).
var _confirm: FormDialog = null
## Restack's and Push stack's dialogs and what follows them.
var _stack: StackFlows = StackFlows.new()
## Checkouts started here: job id -> `{name, start, origin}`; `start` is
## `func(changes: String) -> int` (`keep`, `bring` or `leave`).
var _checkouts: Dictionary[int, Dictionary] = {}
## Tags to push once created: job id -> tag name.
var _tag_pushes: Dictionary[int, String] = {}
## The delete info being loaded (`load_branch_delete_info`), and what for:
## `{job, kind, branch}` with kind `branch` or `worktree`; job -1 when it
## did not start.
var _delete_info: Dictionary = {}
## The worktree the delete form is about: `{path, changed, locked,
## operation, head, unreferenced, branch_info, rebasing}`.
var _worktree_delete: Dictionary = {}
## The `load_worktree_delete_info` job of that form, or -1.
var _worktree_info_job: int = -1
## The remote branch the branch delete form offers since its refs arrived.
var _delete_branch_remote: String = ""
## Run with the checkout's success (`func(ok: bool)`) by the next checkout
## `_checkout` starts (deleting the current branch switches first).
var _switch_then: Callable = Callable()
## Worktree deletions started here, to try again with the same choices:
## path (forward slashes) -> `{force, branch, remote}`.
var _worktree_deletes: Dictionary[String, Dictionary] = {}
## Moves run here by their worktree (`/` paths): `{from, to, undo}`, for
## Try again.
var _worktree_moves: Dictionary[String, Dictionary] = {}
## The worktree Move… moves, and the branch its folder is named after ("" when
## detached).
var _move_from: String = ""
var _move_branch: String = ""
## New worktrees started here, shown once created: job id -> `{setup}`
## (whether to run the repository's setup there).
var _tasks: Dictionary[int, Dictionary] = {}
## Setups started here: job id -> the worktree's path.
var _setups: Dictionary[int, String] = {}
## The shelf the New worktree form restores once it creates (see
## `new_worktree`), "" for none.
var _restore_after: String = ""
## Which flow the form shows (`task`, `branch`, ...), for field changes.
var _form_kind: String = ""
## The new-task folder was edited by hand: stop following the branch name.
var _folder_edited: bool = false
## A folder picked for new tasks to go in (its name still follows the
## branch), or "" for the template's.
var _folder_parent: String = ""
## Asks about unsaved edits before an operation writes over them; set by the
## worktree view (null in tests: nothing asks).
var unsaved: UnsavedEdits = null
## The New worktree dialog's rows under the branch field, its From base
## (a button opening `_base_popover`) and its folder preview line.
var _branch_list: WorktreeBranchList = null
var _base: String = ""
var _base_button: Button = null
var _base_popover: BasePopover = BasePopover.new()
var _folder_label: Label = null
## ✎ and the folder button of the preview line (hidden while the folder is typed).
var _folder_buttons: HBoxContainer = null
## The files being read to open: job -> `{how (see `OpenWith.open_path`),
## toast (its progress, once it takes long)}`.
var _opens: Dictionary[int, Dictionary] = {}
## Switching with local changes: bring them (OK) or leave them (the
## alternative at the left).
var _switch: FormDialog = null
## The checkout the switch dialog is about: `{name, start, origin}`.
var _pending_switch: Dictionary = {}
var _merge_dialog: MergeDialog = null
var _absorb_dialog: AbsorbDialog = null
var _apply_patch: ApplyPatchFlow = null
## Fold in's conflict check is running (a second Fold in waits for it).
var _fold_checking: bool = false
## So is a move's or squash's (`arrange_commits`).
var _arrange_checking: bool = false
## The control that opened the merge dialog (where its job reports).
var _merge_origin: Control = null
## Merges started here: job id -> `{target, shown, mode, commits}`.
var _merges: Dictionary[int, Dictionary] = {}
## Running history edits: their action.
var _rewrites: Dictionary[int, String] = {}
## Undoing a merge commit: keep its changes (OK) or remove the merge.
var _undo_merge: ConfirmationDialog = ConfirmationDialog.new()
var _undo_question: Label = Label.new()
var _keep_merge_button: Button = null
var _remove_merge_button: Button = null
var _pending_undo: Dictionary = {}
## Reset to here: the question, what moves, the pushed warning and a row
## per mode (`keep_staged`, `keep_changes`, `discard`).
var _reset_dialog: ConfirmationDialog = ConfirmationDialog.new()
var _reset_question: Label = Label.new()
var _reset_facts: Label = Label.new()
var _reset_warning: Label = Label.new()
var _reset_warning_row: HBoxContainer = HBoxContainer.new()
var _reset_warning_icon: TextureRect = TextureRect.new()
var _reset_rows: Dictionary[String, Button] = {}
## The commit the reset dialog is about: `{hash, subject, origin}`.
var _pending_reset: Dictionary = {}


func _ready() -> void:
	_form = FORM.instantiate() as FormDialog
	add_child(_form)
	_form.field_changed.connect(_on_form_field)
	_base_popover.base_chosen.connect(_on_base_chosen)
	_form.add_child(_base_popover)
	_confirm = FORM.instantiate() as FormDialog
	add_child(_confirm)
	_switch = FORM.instantiate() as FormDialog
	_switch.canceled.connect(func() -> void: _pending_switch = {})
	add_child(_switch)
	# Two choices as rows (icon, title, hint); Escape or × cancels.
	_undo_merge.title = "Undo merge"
	_hide_buttons(_undo_merge)
	var choices: VBoxContainer = VBoxContainer.new()
	_undo_question.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	choices.add_child(_undo_question)
	_keep_merge_button = _choice_row(&"FileModified", "Keep the changes")
	_keep_merge_button.pressed.connect(func() -> void: _choose_undo("keep_changes"))
	choices.add_child(_keep_merge_button)
	_remove_merge_button = _choice_row(&"History", "Remove the merge")
	_remove_merge_button.pressed.connect(func() -> void: _choose_undo("remove_merge"))
	choices.add_child(_remove_merge_button)
	_undo_merge.add_child(choices)
	add_child(_undo_merge)
	_build_reset_dialog()
	_merge_dialog = MERGE_DIALOG.instantiate() as MergeDialog
	_merge_dialog.start_requested.connect(_start_merge)
	_merge_dialog.pick_requested.connect(_start_pick)
	_merge_dialog.land_requested.connect(_start_land)
	_merge_dialog.compare_requested.connect(compare_requested.emit)
	_merge_dialog.restack_requested.connect(func() -> void: _stack.apply_check(session.current_branch()))
	_merge_dialog.session = session
	add_child(_merge_dialog)
	_absorb_dialog = AbsorbDialog.new()
	_absorb_dialog.absorb_requested.connect(_run_absorb)
	_absorb_dialog.session = session
	add_child(_absorb_dialog)
	_apply_patch = ApplyPatchFlow.new()
	_apply_patch.when_clear = when_clear
	_apply_patch.changes_requested.connect(changes_requested.emit)
	_apply_patch.session = session
	add_child(_apply_patch)
	_stack.ops = self
	add_child(_stack)


func set_session(value: RepoSession) -> void:
	for job: int in _opens.keys():
		_end_open(job)
	if session != null and session.job_finished.is_connected(_on_job_finished):
		session.job_finished.disconnect(_on_job_finished)
		session.version_ready.disconnect(_on_version_ready)
		session.branch_delete_info_ready.disconnect(_on_delete_info)
		session.worktree_delete_info_ready.disconnect(_on_worktree_info)
		session.refs_changed.disconnect(_on_refs_for_delete)
		session.reset_check_ready.disconnect(_on_reset_check)
	session = value
	_stack.session = value
	_base_popover.session = value
	if _merge_dialog != null:
		_merge_dialog.session = value
	if _absorb_dialog != null:
		_absorb_dialog.session = value
	if _apply_patch != null:
		_apply_patch.session = value
	if session != null:
		session.job_finished.connect(_on_job_finished)
		session.version_ready.connect(_on_version_ready)
		session.branch_delete_info_ready.connect(_on_delete_info)
		session.worktree_delete_info_ready.connect(_on_worktree_info)
		session.refs_changed.connect(_on_refs_for_delete)
		session.reset_check_ready.connect(_on_reset_check)


func form() -> FormDialog:
	return _form


## The New worktree dialog's rows, From base, its popover and folder
## preview line ("" while hidden) (for tests and screenshots).
func worktree_branch_list() -> WorktreeBranchList:
	return _branch_list


func new_worktree_base() -> String:
	return _base


func base_button() -> Button:
	return _base_button


func base_popover() -> BasePopover:
	return _base_popover


func folder_preview_text() -> String:
	return _folder_label.text if _folder_label != null and _folder_label.is_visible_in_tree() else ""


func confirm_dialog() -> FormDialog:
	return _confirm


## The bring-or-leave dialog of a switch with local changes.
func switch_dialog() -> FormDialog:
	return _switch


## The keep-or-remove dialog of undoing a merge commit.
func undo_merge_dialog() -> ConfirmationDialog:
	return _undo_merge


func keep_merge_button() -> Button:
	return _keep_merge_button


func remove_merge_button() -> Button:
	return _remove_merge_button


## Reset to here's dialog and its rows by mode (for tests and screenshots).
func reset_dialog() -> ConfirmationDialog:
	return _reset_dialog


func reset_row(mode: String) -> Button:
	return _reset_rows.get(mode)


func reset_facts() -> Label:
	return _reset_facts


func reset_warning() -> Label:
	return _reset_warning


## Hides a choice dialog's button row: its rows are the buttons, and
## Escape or the title bar's × cancels.
func _hide_buttons(dialog: ConfirmationDialog) -> void:
	# Hidden buttons too: a hidden row alone still keeps its height.
	dialog.get_ok_button().hide()
	dialog.get_cancel_button().hide()
	dialog.get_ok_button().get_parent().hide()


## A dialog choice: a full-width button with an icon, a title and a one-line
## hint under it (see `_set_choice_hint`).
func _choice_row(icon: StringName, title: String) -> Button:
	var button: Button = Button.new()
	button.theme_type_variation = &"ChoiceRow"
	var box: MarginContainer = MarginContainer.new()
	box.theme_type_variation = &"ChoiceRowBox"
	box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"ChoiceRowItems"
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var picture: TextureRect = _form_icon(icon)
	picture.name = "Icon"
	row.add_child(picture)
	var lines: VBoxContainer = VBoxContainer.new()
	lines.theme_type_variation = &"ChoiceRowLines"
	lines.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	lines.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var title_label: Label = Label.new()
	title_label.text = title
	lines.add_child(title_label)
	var hint_label: Label = Label.new()
	hint_label.name = "Hint"
	hint_label.theme_type_variation = &"DimLabel"
	hint_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	lines.add_child(hint_label)
	row.add_child(lines)
	box.add_child(row)
	button.add_child(box)
	box.minimum_size_changed.connect(func() -> void:
		button.custom_minimum_size.y = box.get_combined_minimum_size().y)
	return button


func _set_choice_hint(button: Button, hint: String) -> void:
	(button.find_child("Hint", true, false) as Label).text = hint
	button.tooltip_text = hint


func _choose_undo(mode: String) -> void:
	_undo_merge.hide()
	_answer_undo(mode)


func leave_button() -> Button:
	return _switch.alternative_button()


## Errors a dialog here follows up (stash and switch, delete anyway, a merge
## preview that failed), or the banner does (a merge, cherry-pick or revert
## stopped at conflicts), so they need no toast.
func handles_error(error: Dictionary) -> bool:
	var kind: String = String(error.get("kind", ""))
	var command: String = String(error.get("command", ""))
	var stopped: bool = kind == "conflict" and not command.contains("--abort") \
			and (command.contains("merge ") or command.contains("rebase ") or command.begins_with("cherry-pick")
				or command.begins_with("revert"))
	# The merge dialog says why its preview or rebase check failed.
	var previewing: bool = _merge_dialog.visible and (command in ["merge", "rebase", "rebase check"]
			or command.begins_with("merge-tree") or command.begins_with("merge-base") or command.begins_with("rev-parse")
			or command.begins_with("rev-list") or command.begins_with("commit-tree"))
	# The reset dialog says why its check failed.
	previewing = previewing or (_reset_dialog.visible and (command.begins_with("rev-parse")
			or command.begins_with("rev-list")))
	# A failed worktree setup gets its own toast (see `_on_setup_failed`).
	var setup: bool = command.begins_with(SETUP_COMMAND)
	# Hidden edits in the way get the toast with Show edits again: stashing
	# would not take them along.
	var hidden: bool = kind == "local_changes" and session != null \
			and not session.edits_hidden_in(String(error.get("stderr", ""))).is_empty()
	return (kind == "local_changes" and command.begins_with("switch") and not hidden) \
			or (kind == "not_fully_merged" and command.begins_with("branch")) or stopped or previewing or setup


# --- Sync ---------------------------------------------------------------------

## What the Sync button does now (UX.md): `publish`, `pull`, `push`, `sync`
## (pull then push), `force_push` (you rewrote pushed commits of a branch of
## your own: amend, rebase), or `fetch`.
func sync_state() -> String:
	if session == null or not session.is_ready() or session.current_branch().is_empty():
		return "fetch"
	var head: Dictionary = _branch_ref("branch", session.current_branch())
	if String(head.get("upstream", "")).is_empty():
		return "publish" if not session.default_remote().is_empty() else "fetch"
	var ahead: int = int(head.get("ahead", 0))
	var behind: int = int(head.get("behind", 0))
	if ahead > 0 and behind > 0:
		var rewrite: Dictionary = session.upstream_rewrite()
		return "force_push" if not rewrite.is_empty() and not bool(rewrite["shared"]) else "sync"
	if behind > 0:
		return "pull"
	if ahead > 0:
		return "push"
	return "fetch"


## Sync ▾'s Compare versions while the current branch and its upstream
## diverged: `{old, new}`, the upstream → the branch when you rewrote pushed
## commits (amend, rebase), else the branch → the upstream (it was rewritten
## elsewhere); empty when they did not diverge.
func versions_sides() -> Dictionary:
	var upstream: String = upstream_name()
	if upstream.is_empty():
		return {}
	var branch: String = session.current_branch()
	var head: Dictionary = _branch_ref("branch", branch)
	if int(head.get("ahead", 0)) == 0 or int(head.get("behind", 0)) == 0:
		return {}
	if not session.upstream_rewrite().is_empty():
		return {"old": upstream, "new": branch}
	return {"old": branch, "new": upstream}


## The current branch's upstream (`origin/main`), or "".
func upstream_name() -> String:
	if session == null or session.current_branch().is_empty():
		return ""
	return String(_branch_ref("branch", session.current_branch()).get("upstream", ""))


## The Sync button: publish, pull, push, pull then push, force push, or
## fetch. With the pull mode `ff-only`, diverged branches cannot fast-forward,
## so it offers merge or rebase (then the push) instead of failing. A shared
## branch (such as `main`) whose pushed commits you rewrote always asks, with
## Force push as a third choice: pulling would bring the old commits back.
func sync() -> void:
	match sync_state():
		"publish", "push":
			push()
		"pull":
			pull()
		"fetch":
			fetch()
		"force_push":
			force_push()
		"sync":
			var origin: Control = Actions.origin()
			var rewritten: bool = not session.upstream_rewrite().is_empty()
			var mode: String = Core.pull_mode()
			if mode != "ff-only" and not rewritten:
				_pull_then_push(mode, origin)
				return
			var branch: String = session.current_branch()
			var title: String = tr("%s has diverged from its upstream") % branch
			var text: String = tr("Both sides have new commits, so a fast-forward is not possible. Merge or rebase, then push.")
			if rewritten:
				title = tr("You rewrote pushed commits on %s") % branch
				text = tr("Force push replaces them on %s, and others who pulled them must reset. Merging or rebasing brings the old ones back.") % upstream_name()
			if feedback != null and feedback.toasts != null:
				feedback.toasts.show_toast(title, text, "", diverged_fixes(origin))


## The ways on when the current branch and its upstream both have new
## commits (Sync's question, a rejected push's toast): pull with merge or
## rebase, then push (one Pull and push when the pull mode already merges or
## rebases), and Force push… when you rewrote pushed commits.
func diverged_fixes(origin: Control = null) -> Array[Dictionary]:
	var fixes: Array[Dictionary] = []
	var rewritten: bool = not session.upstream_rewrite().is_empty()
	var mode: String = Core.pull_mode()
	if mode != "ff-only" and not rewritten:
		fixes.append({"label": "Pull and push", "run": func() -> void: _pull_then_push(mode, origin)})
	else:
		fixes.append({"label": "Pull and merge", "run": func() -> void: _pull_then_push("merge", origin)})
		fixes.append({"label": "Pull and rebase", "run": func() -> void: _pull_then_push("rebase", origin)})
	if rewritten:
		fixes.append({"label": "Force push…", "run": force_push})
	return fixes


func _pull_then_push(mode: String, origin: Control) -> void:
	_when_worktree_clear(func() -> void:
		var branch: String = session.current_branch()
		var then_push: Callable = func(ok: bool) -> void:
			if ok:
				_track(session.push(false), tr("Pushing %s") % branch, "", Callable(), origin, Callable(), "Pushing")
		_track(session.pull(mode), tr("Pulling %s") % branch, "", then_push, origin, Callable(), "Pulling"))


func fetch() -> int:
	return _track(session.fetch(), tr("Fetching %s") % session.display_name(), "", Callable(), null,
			Callable(), "Fetching")


## `mode` is `ff-only`, `merge`, `rebase`, or empty for the configured one.
func pull(mode: String = "") -> int:
	return _when_worktree_clear(func() -> int:
		return _track(session.pull(mode), tr("Pulling %s") % session.current_branch(), "", Callable(), null,
				Callable(), "Pulling"))


## Fast-forwards the branches only behind their upstream named in `only`,
## every one when it is empty (Repository → Fast-forward ▸); the toast names
## what moved and what was skipped, with Undo.
func fast_forward_branches(only: PackedStringArray = PackedStringArray()) -> int:
	var names: PackedStringArray = only.duplicate()
	if only.is_empty():
		for row: Dictionary in session.fast_forward_candidates():
			names.append(String(row["branch"]))
	return when_clear("branches", names, _fast_forward.bind(only, names.size()))


func _fast_forward(only: PackedStringArray, count: int) -> int:
	var job: int = session.fast_forward_branches(only)
	var doing: String = tr("Fast-forwarding %s") % only[0] if only.size() == 1 \
			else tr("Fast-forwarding 1 branch") if count == 1 else tr("Fast-forwarding %d branches") % count
	return _track(job, doing, "", func(ok: bool) -> void:
		if ok:
			_show_fast_forwarded(job), null, Callable(), "Fast-forwarding")


## The toast after fast-forward `job`: the branches moved, then each one
## skipped with why; Undo when something moved.
func _show_fast_forwarded(job: int) -> void:
	if feedback == null or feedback.toasts == null:
		return
	var done: Dictionary = session.fast_forwarded(job)
	var moved: PackedStringArray = []
	for m: Dictionary in done.get("moved", []) as Array:
		moved.append(String(m["branch"]))
	var skipped: PackedStringArray = []
	for s: Dictionary in done.get("skipped", []) as Array:
		skipped.append(tr("%s skipped: %s") % [String(s["branch"]), _fast_forward_skip(s)])
	if moved.is_empty():
		feedback.toasts.show_toast(tr("Nothing fast-forwarded"), "
".join(skipped))
		return
	var names: String = ", ".join(moved) if moved.size() <= 4 else tr("%d branches") % moved.size()
	var parts: PackedStringArray = [tr("Fast-forwarded %s") % names]
	parts.append_array(skipped)
	feedback.toasts.show_success("  ·  ".join(parts), func() -> void: undo_fast_forward(job, names))


## Why a fast-forward skipped a branch (`RepoSession.fast_forwarded`).
func _fast_forward_skip(skip: Dictionary) -> String:
	match String(skip["reason"]):
		"not_behind":
			return tr("moved since the last refresh")
		"operation":
			var op: String = String(skip["operation"])
			return tr(String(OPERATION_FACTS.get(op, op)))
		"local_changes":
			return tr("local changes in the way")
	return String(skip["text"])


## Puts back what fast-forward `job` moved (`names` for the toasts).
func undo_fast_forward(job: int, names: String) -> void:
	if not session.can_undo_fast_forward(job):
		return
	when_clear("undo_fast_forward", PackedStringArray([str(job)]), func() -> void:
		_track(session.undo_fast_forward(job), tr("Putting back %s") % names, tr("Put back %s") % names))


# --- Push branches and pull requests -------------------------------------------

## Opens a web page; tests replace it to record what was opened.
static var open_url: Callable = func(url: String) -> void: OS.shell_open(url)


## Pushes local branches `names`, checked out or not (a branch's Push,
## Repository → Push ▸): each to its upstream, or published to the default
## remote. One toast names what was pushed and what was skipped and why.
## `then(all_pushed)` runs once the push ended.
func push_branches(names: PackedStringArray, then: Callable = Callable()) -> int:
	var job: int = session.push_branches(names)
	if job < 0:
		if then.is_valid():
			then.call(false)
		return job
	var doing: String = tr("Pushing %s") % names[0] if names.size() == 1 \
			else tr("Pushing %d branches") % names.size()
	return _track(job, doing, "", func(ok: bool) -> void:
		var done: Dictionary = session.branches_pushed(job) if ok else {}
		if ok:
			_show_branches_pushed(done)
		if then.is_valid():
			then.call(ok and (done.get("pushed", []) as Array).size() == names.size()),
			null, Callable(), "Pushing")


## The toast after a push of branches: the branches pushed, then each one
## skipped with why (up-to-date ones need no word).
func _show_branches_pushed(done: Dictionary) -> void:
	if feedback == null or feedback.toasts == null:
		return
	var pushed: PackedStringArray = []
	for item: Dictionary in done.get("pushed", []) as Array:
		pushed.append(String(item["branch"]))
	var skipped: PackedStringArray = []
	for skip: Dictionary in done.get("skipped", []) as Array:
		if String(skip["reason"]) != "up_to_date":
			skipped.append(tr("%s skipped: %s") % [String(skip["branch"]), push_skip_reason(skip)])
	if pushed.is_empty():
		feedback.toasts.show_toast(tr("Nothing pushed"), "  ·  ".join(skipped))
		return
	var names: String = ", ".join(pushed) if pushed.size() <= 4 else tr("%d branches") % pushed.size()
	var parts: PackedStringArray = [tr("Pushed %s") % names]
	parts.append_array(skipped)
	feedback.toasts.show_success("  ·  ".join(parts))


## Why a push leaves a branch out (`RepoSession.branch_push_plan`'s skips),
## lowercase for a toast.
static func push_skip_reason(skip: Dictionary) -> String:
	match String(skip.get("reason", "")):
		"behind":
			return TranslationServer.translate("behind, pull first")
		"diverged":
			return TranslationServer.translate("diverged, pull first")
		"operation":
			var op: String = String(skip["operation"])
			return TranslationServer.translate(String(OPERATION_FACTS.get(op, op)))
		"no_remote":
			return TranslationServer.translate("no remote")
	return TranslationServer.translate("up to date")


## Why a branch can't be pushed, for a greyed item (`skip` from
## `branch_push_plan` or a pull request's `blocked`).
static func push_block(skip: Dictionary) -> String:
	match String(skip.get("reason", "")):
		"behind":
			return "Behind its upstream: pull first"
		"diverged":
			return "Diverged from its upstream: pull first"
		"operation":
			var op: String = String(skip["operation"])
			return String(OPERATION_FACTS.get(op, op))
		"no_remote":
			return "No remote (Repository → Remotes…)"
	return "Nothing to push"


## A branch's Push item: Publish branch for one not on the remote yet.
static func push_label(plan: Dictionary) -> String:
	var items: Array = plan.get("items", []) as Array
	if not items.is_empty() and String((items[0] as Dictionary)["action"]) == "publish":
		return TranslationServer.translate("Publish branch")
	return ""


## Create pull request's label for `pr` (`RepoSession.pull_request`): what
## it pushes first (not a branch it only publishes), in the host's words
## (GitLab's merge requests).
static func pull_request_label(pr: Dictionary) -> String:
	var gitlab: bool = String(pr.get("host", "")) == "GitLab"
	var pushes: PackedStringArray = pr.get("push", PackedStringArray())
	var text: String
	var publish: PackedStringArray = pr.get("publish", PackedStringArray())
	if pushes.is_empty() or (pushes.size() == 1 and not publish.is_empty()):
		text = "Create merge request" if gitlab else "Create pull request"
	elif pushes.size() > 1:
		text = "Push %d branches and create merge request" if gitlab \
				else "Push %d branches and create pull request"
		return TranslationServer.translate(text) % pushes.size()
	else:
		text = "Push and create merge request" if gitlab else "Push and create pull request"
	return TranslationServer.translate(text)


## Create pull request: opens the host's new pull request page for `branch`
## (local or `origin/x`) into `base` (empty: its stack parent, else the
## default branch), after pushing what the page needs; a push that leaves a
## branch out opens nothing.
func create_pull_request(branch: String, base: String = "") -> void:
	var pr: Dictionary = session.pull_request(branch, base)
	if pr.is_empty() or not (pr["blocked"] as Dictionary).is_empty():
		return
	var url: String = String(pr["url"])
	var pushes: PackedStringArray = pr["push"]
	if pushes.is_empty():
		open_url.call(url)
		return
	push_branches(pushes, func(all_pushed: bool) -> void:
		if all_pushed:
			open_url.call(url))


## Web pages ▸ in Remotes…: which kind of host remote `remote_name` is on
## (`github`, `gitlab`, `gitea`, `none`; empty: its name decides).
func set_remote_web_host(remote_name: String, kind: String) -> void:
	if String(remote_info(remote_name).get("web_host", "")) == kind:
		return
	_track(session.set_remote_web_host(remote_name, kind), tr("Updating %s") % remote_name)


## Pushes the current branch; one without an upstream is published (the push
## sets it).
func push() -> int:
	var branch: String = session.current_branch()
	var publishing: bool = sync_state() == "publish"
	return _track(session.push(false), tr("Pushing %s") % branch, "", Callable(), null, Callable(),
			"Publishing" if publishing else "Pushing")


## Asks first. The push is refused unless the remote branch is still where
## the last fetch saw it when asked (a fetch meanwhile does not widen it).
func force_push() -> void:
	var branch: String = session.current_branch()
	var origin: Control = Actions.origin()
	var lease: String = session.push_lease()
	var facts: Array = []
	if not session.upstream_rewrite().is_empty():
		facts.append({"text": tr("Rewritten commits"), "tone": &"warning"})
	var remote: String = upstream_name()
	if remote.is_empty():
		remote = session.default_remote()
	var question: FormDialog = _question("Force push", "Force push", &"GitPush", func() -> void:
			_track(session.force_push(lease), tr("Force pushing %s") % branch, "", Callable(), origin, Callable(),
					"Force pushing"), true)
	question.add_subject(&"GitBranch", branch, facts, "→", remote)
	question.add_note(tr("Refused if %s has commits you haven't fetched.") % remote)
	question.open()


# --- Checkout -------------------------------------------------------------------

## Checks out `name`; with local changes, asks first whether to bring them
## or leave them (then returns -1: the job starts on the answer).
func checkout_branch(branch: String) -> int:
	return _checkout(branch, func(changes: String) -> int: return session.checkout_branch(branch, changes))


## `ref_name` is a remote-tracking ref (`refs/remotes/origin/x`).
func checkout_remote(ref_name: String) -> int:
	var shown: String = ref_name.trim_prefix("refs/remotes/")
	return _checkout(shown, func(changes: String) -> int: return session.checkout_remote(ref_name, changes))


func checkout_commit(oid: String, subject: String) -> void:
	_when_worktree_clear(_ask_checkout_commit.bind(oid, subject))


func _ask_checkout_commit(oid: String, subject: String) -> void:
	var question: FormDialog = _question("Check out commit", "Check out", &"GitCheckout",
			_checkout_detached.bind(oid, subject))
	question.add_subject(&"GitCommit", commit_name(oid, subject), [{"text": tr("Detached HEAD"), "tone": &"warning",
			"tip": tr("New commits are on no branch until you create one.")}])
	question.add_note("New commits are on no branch until you create one.")
	question.open()


func _checkout_detached(oid: String, subject: String) -> void:
	_checkout(ShortHash.subject(subject, oid), func(changes: String) -> int: return session.checkout_commit(oid, changes))


func _checkout(shown: String, start: Callable) -> int:
	var origin: Control = Actions.origin()
	var then: Callable = _switch_then
	_switch_then = Callable()
	return _when_worktree_clear(func() -> int:
		if session.change_count() > 0:
			ask_switch(shown, start, origin, then)
			return -1
		return _start_checkout(shown, start, "keep", origin, then))


## Asks whether to bring the local changes to `name` or leave them here;
## `then` follows the switch (see `_switch_then`).
func ask_switch(shown: String, start: Callable, origin: Control, then: Callable = Callable()) -> void:
	_pending_switch = {"name": shown, "start": start, "origin": origin, "then": then}
	var here: String = _here()
	_switch.begin("Switch with local changes", tr("Bring them to %s") % shown,
			func(_values: Dictionary) -> void: _answer_switch("bring"))
	_switch.narrow()
	_switch.set_ok_icon(AppTheme.icon(&"GitBranch"))
	_switch.set_alternative(tr("Leave them on %s") % here, _answer_switch.bind("leave"))
	var changed: int = int(session.badge().get("changed", 0))
	_switch.add_subject(&"GitBranch", here, [{"text": _files(changed)}] if changed > 0 else [], "→", shown)
	_switch.add_note("Changes left behind are shelved and offered back when you return.")
	_switch.open()


func _answer_switch(changes: String) -> void:
	if _pending_switch.is_empty():
		return
	var entry: Dictionary = _pending_switch
	_pending_switch = {}
	_start_checkout(String(entry["name"]), entry["start"], changes, entry.get("origin") as Control,
			entry.get("then", Callable()))


func _start_checkout(shown: String, start: Callable, changes: String, origin: Control,
		then: Callable = Callable()) -> int:
	var job: int = start.call(changes)
	if job >= 0:
		_checkouts[job] = {"name": shown, "start": start, "origin": origin, "then": then}
	# A switch that asks again about changes (see `_on_job_finished`) passes
	# `then` on to the second try; this one only reports a failure.
	return _track(job, tr("Switching to %s") % shown, "", then, origin, Callable(), "Switching")


## The current branch's name, or "this commit" when detached.
func _here() -> String:
	var branch: String = session.current_branch()
	return branch if not branch.is_empty() else tr("this commit")


# --- Shelves (UX.md Shelves) ----------------------------------------------------

## Asks for a name, then shelves `paths` on the current branch: whole, or
## (`picked`) what is ticked of them, partly ticked files only their ticked lines.
func shelve(paths: PackedStringArray, picked: bool = false) -> void:
	if paths.is_empty():
		return
	var what: String = paths[0].get_file() if paths.size() == 1 else tr("%d files") % paths.size()
	var default_name: String = tr("Changes to %s") % what
	var in_part: int = _shelved_in_part(paths) if picked else 0
	if in_part > 0:
		what = tr("The ticked lines of %s") % what if paths.size() == 1 \
				else tr("%d files (%d in part)") % [paths.size(), in_part]
	_ask_shelf_name(what, default_name, func(shelf_name: String) -> int:
		return session.shelve_picked(paths, shelf_name) if picked else session.shelve(paths, shelf_name))


## Asks for a name, then shelves `lines` (`diff_lines` indices) of the Changes
## diff of `path` (`slot`: a Changes card's, `changes` for One file's).
func shelve_lines(path: String, lines: PackedInt32Array, slot: String = "changes") -> void:
	if lines.is_empty():
		return
	var what: String = tr("Lines of %s") % path.get_file()
	_ask_shelf_name(what, what, func(shelf_name: String) -> int:
		return session.shelve_slot_lines(slot, lines, shelf_name))


## How many of `paths` a picked shelve takes in part: partly ticked modified
## files (new files and files committed as staged go whole).
func _shelved_in_part(paths: PackedStringArray) -> int:
	var count: int = 0
	for path: String in paths:
		var index: int = session.change_index(path)
		if index < 0:
			continue
		var row: Dictionary = session.change_rows(index, 1)[0]
		if String(row.get("pick", "")) == "partial" and String(row.get("code", "")) == "M" \
				and not bool(row.get("as_staged", false)) and not bool(row.get("amending", false)):
			count += 1
	return count


func _ask_shelf_name(what: String, default_name: String, start: Callable) -> void:
	_begin_form("shelve", "Shelve changes", "Shelve", _shelve.bind(start))
	_form.add_note(tr("%s will be put aside on %s and removed from the working copy.") % [what, _here()])
	_form.add_line("name", "Name", default_name)
	_form.validator = func(values: Dictionary) -> String:
		return tr("Name the shelf.") if String(values["name"]).strip_edges().is_empty() else ""
	_form.open()


func _shelve(values: Dictionary, start: Callable) -> void:
	var shelf_name: String = String(values["name"]).strip_edges()
	_track(int(start.call(shelf_name)), "Shelving", tr("Shelved “%s” on %s") % [shelf_name, _here()])


## `shelf` as in `RepoSession.shelves()`.
func restore_shelf(shelf: Dictionary) -> int:
	var oid: String = String(shelf["oid"])
	return when_clear("shelf", PackedStringArray([oid]), func() -> int:
		return _track(session.restore_shelf(oid), tr("Restoring “%s”") % String(shelf["name"])))


func rename_shelf(shelf: Dictionary, shelf_name: String) -> void:
	if not shelf_name.is_empty() and shelf_name != String(shelf["name"]):
		_track(session.rename_shelf(String(shelf["oid"]), shelf_name), "Renaming the shelf")


## Moves `shelf` to local branch `branch` (UX.md Shelves: Move to branch);
## the toast offers Undo.
func move_shelf(shelf: Dictionary, branch: String) -> void:
	var oid: String = String(shelf["oid"])
	var job: int = session.move_shelf(oid, branch)
	if job < 0:
		return
	_track(job, tr("Moving “%s”") % String(shelf["name"]), tr("Moved “%s” to %s") % [String(shelf["name"]), branch],
			Callable(), null, func() -> void:
				if session.can_undo_shelf_move(oid):
					_track(session.undo_shelf_move(oid), tr("Moving “%s” back") % String(shelf["name"])))


func restore_shelf_files(shelf: Dictionary, paths: PackedStringArray) -> void:
	if paths.is_empty():
		return
	when_clear("files", paths, func() -> void:
		_track(session.restore_shelf_files(String(shelf["oid"]), paths),
				tr("Restoring %s") % paths[0].get_file() if paths.size() == 1 \
				else tr("Restoring %d files") % paths.size()))


## Discards `paths` from `shelf` after the delete form: the files and the
## shelf they leave. The toast offers Undo.
func discard_shelf_files(shelf: Dictionary, paths: PackedStringArray) -> void:
	if paths.is_empty():
		return
	var codes: Dictionary[String, String] = {}
	for file: Dictionary in session.shelf_files(String(shelf["oid"])):
		codes[String(file["path"])] = String(file["code"])
	var one: bool = paths.size() == 1
	_begin_form("discard_shelf_file", "Discard shelved file" if one else "Discard shelved files", "Discard",
			func(_values: Dictionary) -> void:
				var names: Array[Dictionary] = [{"icon": _file_icon(codes.get(paths[0], "")),
					"text": paths[0] if one else tr("%d files") % paths.size()},
					{"icon": &"GitShelf", "text": String(shelf["name"])}]
				_track(session.discard_shelf_files(String(shelf["oid"]), paths), "Discarding shelved file",
						"Discarded shelved file", Callable(), null, undo_shelf_discard, "", names))
	_form.narrow()
	if one:
		_form.add_item("file", _file_icon(codes.get(paths[0], "")), paths[0], true, true,
				[_fact(String(shelf["name"]), &"", "", &"GitShelf")], false, "", codes.get(paths[0], ""))
	else:
		var items: Array = []
		for path: String in paths:
			items.append({"icon": _file_icon(codes.get(path, "")), "text": path, "code": codes.get(path, "")})
		_form.add_items(items)
		_form.add_item("shelf", &"GitShelf", String(shelf["name"]), true, true)
	_form.make_destructive()
	_form.open()


## Discards `shelf` after the delete form: the shelf with its files, branch
## and age. The toast offers Undo.
func discard_shelf(shelf: Dictionary) -> void:
	var oid: String = String(shelf["oid"])
	var shelf_name: String = String(shelf["name"])
	_begin_form("discard_shelf", "Discard shelf", "Discard", func(_values: Dictionary) -> void:
		var names: Array[Dictionary] = [{"icon": &"GitShelf", "text": shelf_name}]
		_track(session.discard_shelf(oid), "Discarding shelf", "Discarded shelf", Callable(), null,
				undo_shelf_discard, "", names))
	_form.narrow()
	_form.add_item("shelf", &"GitShelf", shelf_name, true, true, _shelf_facts(shelf))
	_form.make_destructive()
	_form.open()
	if session.shelf_files(oid).is_empty():
		# The count follows once the files are read.
		session.shelf_files_loaded.connect(func(loaded: String) -> void:
			if loaded == oid and _form_kind == "discard_shelf" and _form.visible:
				_form.set_item_facts("shelf", _shelf_facts(shelf)), CONNECT_ONE_SHOT)
		session.load_shelf_files(oid)


## A shelf's facts in its discard form: its files (once read), its branch,
## its age and "auto" for an automatic shelf.
func _shelf_facts(shelf: Dictionary) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	var files: int = session.shelf_files(String(shelf["oid"])).size()
	if files > 0:
		out.append(_fact(_files(files)))
	var branch: String = String(shelf["branch"])
	if not branch.is_empty():
		out.append(_fact(branch, &"", "", &"GitBranch"))
	out.append(_fact(ago(int(Time.get_unix_time_from_system()) - int(shelf["time"]))))
	if bool(shelf["auto"]):
		out.append(_fact(tr("auto"), &"", tr("Left when switching branch")))
	return out


## Asks before Changes discards: `files` are `{path, code, original_path,
## unsaved}` (a row each, a new file marked: it leaves the disk; a renamed one
## says from where; one with unsaved edits, which go too, says so), `lines`
## the number of diff lines when discarding lines of the one file. While
## amending the files go back to the commit being amended, which the form
## says. Past `max_rows` files
## the rest are counted. Runs `run` on Discard.
func confirm_discard(files: Array[Dictionary], run: Callable, amending: bool = false, lines: int = 0,
		max_rows: int = 100) -> void:
	var ok_text: String = tr("Discard")
	if lines == 0 and files.size() > 1:
		ok_text = tr("Discard %d files") % files.size()
	_begin_form("discard", "Discard working edits" if amending else "Discard changes", ok_text,
			func(_values: Dictionary) -> void: run.call())
	_form.narrow()
	if amending:
		_form.add_note("Back to the commit being amended. Uncheck to leave out instead.")
	var items: Array[Dictionary] = []
	for file: Dictionary in files.slice(0, max_rows):
		var code: String = String(file.get("code", ""))
		var facts: Array[Dictionary] = []
		if lines > 0:
			facts.append(_fact(tr("1 line") if lines == 1 else tr("%d lines") % lines))
		elif code == "?":
			facts.append(_fact(tr("new file"), &"warning", tr("Not in git yet: it leaves the disk")))
		elif code == "D":
			facts.append(_fact(tr("deleted")))
		elif code == "R":
			facts.append(_fact(tr("renamed"), &"", tr("From %s") % String(file.get("original_path", ""))))
		if lines == 0 and bool(file.get("unsaved", false)):
			facts.append(_fact(tr("Unsaved"), &"warning"))
		items.append({"icon": _file_icon(code), "text": String(file["path"]), "facts": facts, "code": code})
	if items.size() == 1:
		_form.add_item("file", items[0]["icon"], items[0]["text"], true, true, items[0]["facts"], false, "",
				items[0]["code"])
	else:
		_form.add_items(items)
	if files.size() > max_rows:
		_form.add_note(tr("and %d more") % (files.size() - max_rows))
	_form.make_destructive()
	_form.open()
	_form.get_ok_button().grab_focus()


## The icon of a file with change `code` (as in the file lists).
static func _file_icon(code: String) -> StringName:
	return FileRowPainter.CODE_ICONS.get(code, &"FileModified")


func undo_shelf_discard() -> void:
	if session.can_undo_shelf_discard():
		_track(session.undo_shelf_discard(), "Restoring the shelf")


# --- Branches -----------------------------------------------------------------

## Asks for a name and creates a branch at `start` (a ref or hash, shown as
## `start_label`).
func new_branch(start: String, start_label: String) -> void:
	_begin_form("branch", "New branch", "Create branch", _create_branch.bind(start))
	_form.add_note(tr("Starting at %s.") % start_label)
	_form.add_line("name", "Name", "", true)
	_form.add_check("checkout", "Check out the new branch", true)
	_form.validator = _check_branch_name.bind("")
	_form.open()


func _create_branch(values: Dictionary, start: String) -> void:
	var branch: String = String(values["name"])
	var here: bool = start == "HEAD" or start == "refs/heads/" + session.current_branch()
	if bool(values["checkout"]) and here:
		# From the current commit, local changes simply come along.
		var origin: Control = Actions.origin()
		_when_worktree_clear(func() -> int:
			return _start_checkout(branch, _create_and_switch.bind(branch, start), "keep", origin))
	elif bool(values["checkout"]):
		_checkout(branch, _create_and_switch.bind(branch, start))
	else:
		_track(session.create_branch(branch, start, false), tr("Creating %s") % branch, tr("Created branch %s") % branch)


## Creates `name` at `start` and switches to it; bringing or leaving local
## changes takes two steps (create, then a checkout that handles them).
func _create_and_switch(changes: String, branch: String, start: String) -> int:
	if changes == "keep":
		return session.create_branch(branch, start, true)
	session.create_branch(branch, start, false)
	return session.checkout_branch(branch, changes)


func rename_branch(branch: String) -> void:
	_begin_form("rename", "Rename branch", "Rename", _rename_branch.bind(branch))
	_form.add_note(tr("Renaming %s.") % branch)
	_form.add_line("name", "New name", branch, true)
	_form.validator = _check_branch_name.bind(branch)
	_form.open()


func _rename_branch(values: Dictionary, old: String) -> void:
	var new: String = String(values["name"])
	if new != old:
		_track(session.rename_branch(old, new), tr("Renaming %s") % old, tr("Renamed %s to %s") % [old, new],
				Callable(), null, func() -> void:
					if session.can_undo_rename_branch(old, new):
						_track(session.undo_rename_branch(old, new), tr("Renaming %s back") % new))


## Why local `branch` cannot be deleted, or "" when it can: deleting the
## branch checked out here switches to the base's branch first (in a linked
## worktree it deletes the worktree), so the base's own branch while checked
## out here cannot go, nor a branch checked out in the main worktree.
func branch_delete_block(branch: String) -> String:
	var ref: Dictionary = _branch_ref("branch", branch)
	if ref.is_empty():
		return tr("No branch checked out")
	var holder: String = String(ref.get("worktree", ""))
	if bool(ref["is_head"]) or (not holder.is_empty() and Paths.same(holder, session.toplevel())):
		if not _this_worktree().is_empty() and not bool(_this_worktree()["is_main"]):
			return ""
		var base: String = base_branch()
		if base.is_empty():
			return tr("No main branch")
		if base == branch:
			return tr("Switch away from %s first") % branch
		var base_holder: String = String(_branch_ref("branch", base).get("worktree", ""))
		if not base_holder.is_empty() and not Paths.same(base_holder, session.toplevel()):
			return tr("%s is checked out in another worktree") % base
		return ""
	var wt: Dictionary = _worktree_at(holder)
	if not wt.is_empty() and bool(wt["is_main"]):
		return tr("%s is checked out in the main worktree") % branch
	return ""


## The local branch of the base (`main` for `origin/main`), or "".
func base_branch() -> String:
	var base: String = session.default_base()
	for remote: String in session.remotes():
		if base.begins_with(remote + "/"):
			return base.trim_prefix(remote + "/")
	return base


## Asks before deleting `branch`, saying what goes with it: commits merged
## nowhere else, commits not pushed, its worktree, and its remote branch
## (offered, ticked once the check finds the base has all its changes). It
## opens at once; what the check finds fills in.
func delete_branch(branch: String) -> void:
	# Deleting it switches away, or takes its worktree along.
	when_clear("branches", PackedStringArray([branch]), func() -> void:
		_open_branch_delete(_start_delete_info(branch, {"kind": "branch"})))


## Starts the delete info of `branch` for `what` (see `_delete_info`) and
## returns what is known already (`checked` false). When the branch is not
## read yet nothing starts and the info comes from its ref.
func _start_delete_info(branch: String, what: Dictionary) -> Dictionary:
	var job: int = session.load_branch_delete_info(branch)
	_delete_info = what
	_delete_info["job"] = job
	_delete_info["branch"] = branch
	var info: Dictionary = session.branch_delete_info() if job >= 0 else {}
	if info.is_empty() or String(info["branch"]) != branch:
		var ref: Dictionary = _branch_ref("branch", branch)
		var here: bool = bool(ref.get("is_head", false))
		info = {"branch": branch, "base": "", "not_in_base": 0, "squashed": false, "checked": false,
			"ahead": 0, "remote": "", "is_head": here, "worktree": "" if here else String(ref.get("worktree", ""))}
		# Not read yet: it starts once the refs are (`_on_refs_for_delete`).
		_delete_info["job"] = -1
		_delete_info["waiting"] = true
	return info


## Whether the delete info's check is running or waits for the refs.
func _delete_info_pending() -> bool:
	return int(_delete_info.get("job", -1)) >= 0 or bool(_delete_info.get("waiting", false))


## The refs arrived while a delete form waited for them: start its check,
## with what the refs say (the remote branch, commits not pushed).
func _on_refs_for_delete() -> void:
	if not bool(_delete_info.get("waiting", false)) or not _form.visible:
		return
	var what: Dictionary = _delete_info.duplicate()
	what.erase("waiting")
	var branch: String = String(what["branch"])
	var info: Dictionary = _start_delete_info(branch, what)
	if int(_delete_info["job"]) < 0:
		return
	var kind: String = String(what["kind"])
	if kind == "worktree" and _form_kind == "delete_worktree":
		_worktree_delete["branch_info"] = info
		_form.set_item_facts("delete_branch", _worktree_branch_facts(info, true))
		if not String(info["remote"]).is_empty() and _form.field("remote") == null:
			_form.add_item("remote", &"GitRemote", String(info["remote"]), false, false, [], true)
			_form.set_field_visible("remote", bool(_form.values().get("delete_branch", false)))
	elif kind == "branch" and _form_kind == "delete_branch":
		_form.set_item_facts("branch", _branch_facts(info, true))
		if not String(info["remote"]).is_empty() and _form.field("remote") == null:
			_delete_branch_remote = String(info["remote"])
			_form.add_item("remote", &"GitRemote", _delete_branch_remote, false)
	_form.fit()


## Whether the delete info found the base has all of the branch's changes.
static func _merged(info: Dictionary) -> bool:
	return bool(info.get("checked", false)) and int(info["not_in_base"]) == 0


func _on_delete_info(job: int) -> void:
	if _delete_info.is_empty() or int(_delete_info["job"]) != job:
		return
	var what: Dictionary = _delete_info
	_delete_info = {}
	var info: Dictionary = session.branch_delete_info()
	if info.is_empty() or String(info["branch"]) != String(what["branch"]) or not _form.visible:
		return
	if String(what["kind"]) == "worktree" and _form_kind == "delete_worktree":
		_show_worktree_branch(info)
	elif String(what["kind"]) == "branch" and _form_kind == "delete_branch":
		_form.set_item_facts("branch", _branch_facts(info))
		_form.suggest_item("remote", _merged(info))


func _open_branch_delete(info: Dictionary) -> void:
	var branch: String = String(info["branch"])
	var here: bool = bool(info["is_head"])
	var wt: Dictionary = _worktree_at(String(info["worktree"]))
	if here and not bool(_this_worktree().get("is_main", true)):
		wt = _this_worktree()
	_delete_branch_remote = ""
	_begin_delete_form("delete_branch", "Delete branch", wt, _submit_branch_delete.bind(info, wt))
	_form.add_item("branch", &"GitBranch", branch, true, true, _branch_facts(info, _delete_info_pending()))
	if not wt.is_empty():
		_form.add_item("folder", &"Folder", _folder_name(String(wt["path"])), true, true, _worktree_facts(wt),
				false, String(wt["path"]))
	var remote: String = String(info["remote"])
	if not remote.is_empty():
		_form.add_item("remote", &"GitRemote", remote, _merged(info))
	if wt.is_empty() and here:
		_form.add_aside(&"GitBranch", tr("Switches to %s") % base_branch())
	_form.open()


## Starts a delete form for worktree `wt` ({}: none) that runs
## `submit(values, shelving)`. Its button is Delete, or with changed files
## there Shelve and delete, with Discard and delete apart at the left end
## (alone when git can't shelve them: files in conflict).
func _begin_delete_form(kind: String, title_text: String, wt: Dictionary, submit: Callable) -> void:
	# `submit` has its own arguments bound: these two go before them.
	var run: Callable = func(kept: bool) -> void: submit.call(_form.values(), kept)
	var shelving: bool = _can_shelve(wt)
	var ok_text: String = "Shelve and delete" if shelving \
			else "Discard and delete" if int(wt.get("changed", 0)) > 0 else "Delete"
	_begin_form(kind, title_text, ok_text, func(_values: Dictionary) -> void: run.call(shelving))
	_form.narrow()
	if shelving:
		_form.set_ok_icon(AppTheme.icon(&"GitShelf"))
		_form.set_alternative("Discard and delete", run.bind(false), true)
	else:
		_form.make_destructive()


## A fact of a delete form's row (see `FormDialog.add_item`): a badge, with
## `tip` as its tooltip and `icon` (else the tone's).
static func _fact(text: String, tone: StringName = &"", tip: String = "", icon: StringName = &"") -> Dictionary:
	return {"text": text, "tone": tone, "tip": tip, "icon": icon}


## What deleting the branch of `info` loses, a badge each: commits whose
## changes are not in main and commits not pushed (warnings), else that it
## is merged (or squash-merged); before the check, a spinner while it is
## checking (`pending`), or that it could not.
func _branch_facts(info: Dictionary, pending: bool = false) -> Array[Dictionary]:
	var base: String = String(info["base"])
	var ahead: int = int(info["ahead"])
	var out: Array[Dictionary] = []
	if not bool(info.get("checked", true)):
		out.append({"text": tr("Checking…"), "busy": true} if pending else _fact(tr("could not check"), &"warning"))
	elif int(info["not_in_base"]) > 0:
		out.append(_fact(tr("%d not in %s") % [int(info["not_in_base"]), base], &"warning",
				tr("Commits whose changes %s does not have") % base))
	elif base.is_empty():
		pass
	elif bool(info.get("squashed", false)):
		out.append(_fact(tr("squash-merged"), &"success", tr("Its changes are in %s, squashed into one commit") % base))
	else:
		out.append(_fact(tr("merged"), &"success", tr("Merged into %s") % base))
	if ahead > 0:
		out.append(_fact(tr("%d not pushed") % ahead, &"warning"))
	return out


## Whether deleting worktree `wt` (`changed`, `conflicts`) can shelve its
## changes first: git can't while files are in conflict.
static func _can_shelve(wt: Dictionary) -> bool:
	return int(wt.get("changed", 0)) > 0 and int(wt.get("conflicts", 0)) == 0 and not bool(wt.get("prunable", false))


## What deleting worktree `wt` (`changed`, `conflicts`, `locked`) touches
## there: its changed files (a warning) and its lock.
func _worktree_facts(wt: Dictionary) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	var changed: int = int(wt.get("changed", 0))
	if changed > 0:
		out.append(_fact(tr("1 changed file") if changed == 1 else tr("%d changed files") % changed, &"warning",
				tr("Conflicts: can't be shelved") if int(wt.get("conflicts", 0)) > 0 else ""))
	if bool(wt.get("locked", false)):
		out.append(_fact(tr("locked"), &"", "", &"Lock"))
	return out


static func _folder_name(path: String) -> String:
	return path.replace("\\", "/").trim_suffix("/").get_file()


func _submit_branch_delete(values: Dictionary, shelving: bool, info: Dictionary, wt: Dictionary) -> void:
	var branch: String = String(info["branch"])
	var shown_remote: String = String(info["remote"]) if not String(info["remote"]).is_empty() else _delete_branch_remote
	var remote: String = shown_remote if bool(values.get("remote", false)) else ""
	if not wt.is_empty():
		var force: bool = int(wt.get("changed", 0)) > 0 or bool(wt.get("locked", false))
		delete_requested.emit(String(wt["path"]), force, branch, remote, {}, shelving)
	elif bool(info["is_head"]):
		_switch_then = func(ok: bool) -> void:
			if ok:
				_run_branch_delete(branch, remote, "", false)
		var base: String = base_branch()
		if _branch_ref("branch", base).is_empty():
			checkout_remote("refs/remotes/" + session.default_base())
		else:
			checkout_branch(base)
	else:
		_run_branch_delete(branch, remote, "", false)


## Deletes `branch` (unless "") with remote branch `remote` (unless "") and
## worktree `worktree` (unless ""), offering Undo. The toast says what kind
## of thing goes ("Deleting worktree and branch") and names each.
## `shelving` puts the worktree's changes on a shelf first; the toast names
## the shelf (edits hidden there get one either way).
func _run_branch_delete(branch: String, remote: String, worktree: String, force: bool, shelving: bool = false) -> int:
	var kind: String = "worktree and branch" if not worktree.is_empty() and not branch.is_empty() \
			else "remote branch" if branch.is_empty() else "branch"
	var names: Array[Dictionary] = []
	if not worktree.is_empty() and not branch.is_empty():
		names.append({"icon": &"GitWorktree", "text": _folder_name(worktree)})
	if not branch.is_empty():
		names.append({"icon": &"GitBranch", "text": branch})
	if not remote.is_empty():
		names.append(remote_name_row(remote))
	var id: String = branch if not branch.is_empty() else remote
	var job: int = session.delete_branch_with(branch, remote, worktree, force, shelving)
	var undo: Callable = _undo_branch_delete.bind(id, kind, names)
	if not worktree.is_empty():
		return _track(job, DELETING[kind], "", _show_shelved.bind(job, DELETED[kind], names,
				PackedStringArray([worktree]), undo), null, Callable(), "", names)
	return _track(job, DELETING[kind], DELETED[kind], Callable(), null, undo, "", names)


## The success toast of delete `job` (`text`, with `names`) of `worktrees`:
## when it shelved changes there first, with a row for the files on their
## shelves and Show shelf, beside `undo`'s button when valid. Nothing when it
## failed.
func _show_shelved(ok: bool, job: int, text: String, names: Array[Dictionary], worktrees: PackedStringArray,
		undo: Callable = Callable(), message: String = "", actions: Array[Dictionary] = []) -> void:
	if not ok or feedback == null or feedback.toasts == null:
		return
	var files: int = 0
	var oids: PackedStringArray = PackedStringArray()
	for path: String in worktrees:
		var shelf: Dictionary = session.deleted_worktree_shelf(path)
		if not shelf.is_empty():
			files += int(shelf["files"])
			oids.append(String(shelf["oid"]))
	var rows: Array[Dictionary] = names.duplicate()
	var more: Array[Dictionary] = actions.duplicate()
	if not oids.is_empty():
		rows.append({"icon": &"GitShelf", "text": tr("1 file shelved") if files == 1
				else tr("%d files shelved") % files})
		more.append({"label": "Show shelf" if oids.size() == 1 else "Show shelves",
			"run": func() -> void: shelf_requested.emit(oids[0]), "stay": not actions.is_empty()})
	var panel: PanelContainer = feedback.toasts.show_success(text, undo, "Undo", rows, message, more)
	if undo.is_valid():
		feedback.tie_undo(session, job, panel)


func _undo_branch_delete(id: String, kind: String, names: Array[Dictionary]) -> void:
	_track(session.undo_branch_delete(id), RESTORING[kind], RESTORED[kind], Callable(), null, Callable(), "", names)


## A toast's row for remote branch `remote_ref`, named as git names it:
## "origin/feature".
func remote_name_row(remote_ref: String) -> Dictionary:
	return {"icon": &"GitRemote", "text": remote_ref}


## Asks before deleting remote branch `remote_ref` (`origin/x`), offering
## to delete the local branch that tracks it (ticked when it has nothing
## the remote lacks).
func delete_remote_branch(remote_ref: String) -> void:
	var local: Dictionary = {}
	for ref: Dictionary in session.branch_refs():
		if String(ref["kind"]) == "branch" and String(ref["upstream"]) == remote_ref \
				and String(ref.get("worktree", "")).is_empty() and not bool(ref["is_head"]):
			local = ref
	_begin_form("delete_remote", "Delete remote branch", "Delete", func(values: Dictionary) -> void:
		var branch: String = String(local["short_name"]) if bool(values.get("local", false)) else ""
		_run_branch_delete(branch, remote_ref, "", false))
	_form.narrow()
	_form.add_item("", &"GitRemote", remote_ref, true, true, [_fact(tr("gone for everyone"), &"warning")])
	if not local.is_empty():
		var ahead: int = int(local["ahead"])
		var facts: Array[Dictionary] = [_fact(tr("all pushed"), &"success")] if ahead == 0 \
				else [_fact(tr("1 not pushed") if ahead == 1 else tr("%d not pushed") % ahead, &"warning")]
		_form.add_item("local", &"GitBranch", String(local["short_name"]), ahead == 0, false, facts)
	_form.make_destructive()
	_form.open()


## The remote of remote branch `remote_ref` (`origin` for `origin/x`).
func _remote_of(remote_ref: String) -> String:
	var found: String = remote_ref.get_slice("/", 0)
	for remote: String in session.remotes():
		if remote_ref.begins_with(remote + "/") and remote.length() > found.length():
			found = remote
	return found


## The worktree at `path` (`session.worktrees()` entry), or empty.
func _worktree_at(path: String) -> Dictionary:
	if path.is_empty():
		return {}
	for wt: Dictionary in session.worktrees():
		if Paths.same(String(wt["path"]), path):
			return wt
	return {}


## This worktree's entry in `session.worktrees()`, or empty.
func _this_worktree() -> Dictionary:
	return _worktree_at(session.toplevel())


## Lets the user pick the remote branch `branch` tracks (or none).
func set_upstream(branch: String) -> void:
	var current: String = String(_branch_ref("branch", branch).get("upstream", ""))
	var options: PackedStringArray = PackedStringArray([NO_UPSTREAM])
	var selected: int = 0
	for ref: Dictionary in session.branch_refs():
		if String(ref["kind"]) == "remote":
			options.append(String(ref["short_name"]))
			if String(ref["short_name"]) == current:
				selected = options.size() - 1
	_begin_form("upstream", "Set upstream", "Save", _save_upstream.bind(branch))
	_form.add_note(tr("The branch %s follows.") % branch)
	_form.add_choice("upstream", "Upstream", options, selected)
	_form.open()


func _save_upstream(values: Dictionary, branch: String) -> void:
	var upstream: String = String(values["upstream"])
	var none: bool = upstream == NO_UPSTREAM
	_track(session.set_upstream(branch, "" if none else upstream), "Setting the upstream",
			tr("%s no longer follows a remote branch") % branch if none else tr("%s now follows %s") % [branch, upstream])


func _check_branch_name(values: Dictionary, current: String) -> String:
	var branch: String = String(values.get("name", ""))
	var error: String = Core.ref_name_error(branch)
	if not error.is_empty():
		return tr(error)
	if branch != current and not _branch_ref("branch", branch).is_empty():
		return tr("A branch named %s already exists.") % branch
	return ""


func _branch_ref(kind: String, short_name: String) -> Dictionary:
	for ref: Dictionary in session.branch_refs():
		if String(ref["kind"]) == kind and String(ref["short_name"]) == short_name:
			return ref
	return {}


# --- Tags ---------------------------------------------------------------------

## Asks for a name (and an optional message, which makes it annotated) and
## tags `target` (shown as `target_label`).
func new_tag(target: String, target_label: String) -> void:
	_begin_form("tag", "New tag", "Create tag", _create_tag.bind(target))
	_form.add_note(tr("On %s.") % target_label)
	_form.add_line("name", "Name", "", true)
	_form.add_text("message", "Message", "", "Optional; a message makes an annotated tag")
	var remote: String = session.default_remote()
	if not remote.is_empty():
		_form.add_check("push", tr("Push it to %s") % remote, false)
	_form.validator = _check_tag_name
	_form.open()


func _create_tag(values: Dictionary, target: String) -> void:
	var tag_name: String = String(values["name"])
	var job: int = session.create_tag(tag_name, target, String(values["message"]))
	if job >= 0 and bool(values.get("push", false)):
		_tag_pushes[job] = tag_name
	_track(job, tr("Creating tag %s") % tag_name)


func _check_tag_name(values: Dictionary) -> String:
	var tag_name: String = String(values.get("name", ""))
	var error: String = Core.ref_name_error(tag_name)
	if not error.is_empty():
		return tr(error)
	for tag: Dictionary in session.tags():
		if String(tag["name"]) == tag_name:
			return tr("A tag named %s already exists.") % tag_name
	return ""


## Asks before deleting `tag_name`, offering to delete it on the default
## remote too (off: tags are often releases others use).
func delete_tag(tag_name: String) -> void:
	var remote: String = session.default_remote()
	_begin_form("delete_tag", "Delete tag", "Delete", func(values: Dictionary) -> void:
		var there: String = remote if bool(values.get("remote", false)) else ""
		var names: Array[Dictionary] = [{"icon": &"GitTag", "text": tag_name}]
		if not there.is_empty():
			names.append({"icon": &"GitRemote", "text": tr("%s on %s") % [tag_name, there]})
		_track(session.delete_tag(tag_name, there), "Deleting tag", "", Callable(), null, Callable(), "", names))
	_form.narrow()
	_form.add_item("", &"GitTag", tag_name, true, true)
	if not remote.is_empty():
		_form.add_item("remote", &"GitRemote", remote, false, false, [_fact(tr("gone for everyone"), &"warning")])
	_form.make_destructive()
	_form.open()


func push_tag(tag_name: String) -> int:
	return _track(session.push_tag(tag_name), tr("Pushing tag %s") % tag_name,
			tr("Pushed tag %s to %s") % [tag_name, session.default_remote()])


## Push all tags…: one ticked row per tag the remote lacks (untick any),
## then the tags it has at another commit, greyed (a push would be refused).
func push_all_tags() -> void:
	var remote: String = session.default_remote()
	var local: PackedStringArray = session.local_only_tags()
	if remote.is_empty() or local.is_empty():
		return
	_begin_form("push_tags", "Push tags", "Push", func(values: Dictionary) -> void:
		var picked: PackedStringArray = _picked_tags(values, local)
		if picked.is_empty():
			return
		var doing: String = tr("Pushing tag %s") % picked[0] if picked.size() == 1 \
				else tr("Pushing %d tags") % picked.size()
		var done: String = tr("Pushed tag %s to %s") % [picked[0], remote] if picked.size() == 1 \
				else tr("Pushed %d tags to %s") % [picked.size(), remote]
		_track(session.push_tags(picked), doing, done))
	_form.narrow()
	_form.add_note(tr("To %s.") % remote)
	var items: Array = []
	for tag_name: String in local:
		items.append({"key": "tag:" + tag_name, "icon": &"GitTag", "text": tag_name})
	_form.add_items(items)
	for row: Dictionary in session.tag_rows():
		if String(row["state"]) == "differs":
			var check: CheckBox = _form.add_item("differs:" + String(row["name"]), &"GitTag", String(row["name"]),
					false, false, [_fact(tr("%s has it at another commit") % remote, &"warning")])
			check.disabled = true
			(check.get_parent() as Control).modulate.a = 0.6
	_form.set_ok_icon(AppTheme.icon(&"GitPush"))
	# The button names how many go: "Push 3 tags".
	_form.validator = func(values: Dictionary) -> String:
		var count: int = _picked_tags(values, local).size()
		_form.ok_button_text = tr("Push 1 tag") if count == 1 else tr("Push %d tags") % count
		return "" if count > 0 else "Tick a tag to push"
	_form.open()


static func _picked_tags(values: Dictionary, local: PackedStringArray) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for tag_name: String in local:
		if bool(values.get("tag:" + tag_name, false)):
			out.append(tag_name)
	return out


## Fetches `tag_name`, a tag only the default remote has.
func fetch_tag(tag_name: String) -> int:
	return _track(session.fetch_tag(tag_name), tr("Fetching tag %s") % tag_name,
			tr("Fetched tag %s") % tag_name)


## Delete on origin…: deletes `tag_name` on the default remote only (a tag
## this repository doesn't have). Gone for everyone, with no Undo.
func delete_remote_tag(tag_name: String) -> void:
	var remote: String = session.default_remote()
	if remote.is_empty():
		return
	var question: FormDialog = _question("Delete tag on remote", "Delete", &"", func() -> void:
		_track(session.delete_remote_tag(tag_name), tr("Deleting tag %s on %s") % [tag_name, remote], "",
				Callable(), null, Callable(), "",
				[{"icon": &"GitRemote", "text": tr("%s on %s") % [tag_name, remote]}]), true)
	question.add_subject(&"GitTag", tag_name, [_fact(tr("gone for everyone"), &"warning")], "on", remote)
	question.open()


# --- Remotes ------------------------------------------------------------------

func add_remote() -> void:
	_begin_form("remote", "Add remote", "Add", func(values: Dictionary) -> void:
		var remote_name: String = String(values["name"])
		_track(session.add_remote(remote_name, String(values["url"])), tr("Adding %s") % remote_name, "",
				Callable(), null, Callable(), "Fetching"))
	_form.add_line("name", "Name", "origin" if session.remotes().is_empty() else "", true)
	_form.add_line("url", "URL", "", false, "https://… or git@…")
	_form.validator = _check_remote.bind("", true)
	_form.open()


## Fetches remote `remote_name` alone (Remotes…' Fetch).
func fetch_remote(remote_name: String) -> int:
	return _track(session.fetch_remote(remote_name), tr("Fetching %s") % remote_name, "", Callable(), null,
			Callable(), "Fetching")


## Remote `remote_name` as `RepoSession.remote_list` lists it, or {}.
func remote_info(remote_name: String) -> Dictionary:
	for remote: Dictionary in session.remote_list():
		if String(remote["name"]) == remote_name:
			return remote
	return {}


## Remote `remote_name`'s fetch URL, or "".
func remote_url(remote_name: String) -> String:
	return String(remote_info(remote_name).get("fetch_url", ""))


## Whether pushes to `remote` (a `remote_list` row) go elsewhere than its
## fetch URL.
static func has_push_url(remote: Dictionary) -> bool:
	for url: String in PackedStringArray(remote.get("push_urls", PackedStringArray())):
		if url != String(remote.get("fetch_url", "")):
			return true
	return false


func edit_remote_url(remote_name: String) -> void:
	var remote: Dictionary = remote_info(remote_name)
	_begin_form("remote_url", "Change URL", "Save", func(values: Dictionary) -> void:
		_track(session.set_remote_url(remote_name, String(values["url"])), tr("Updating %s") % remote_name))
	_form.add_note(tr("Where %s fetches from; pushes keep their own URL.") % remote_name if has_push_url(remote)
			else tr("Where %s fetches from and pushes to.") % remote_name)
	_form.add_line("url", "URL", String(remote.get("fetch_url", "")))
	_form.validator = func(values: Dictionary) -> String:
		return tr("Enter a URL.") if String(values["url"]).is_empty() else ""
	_form.open()


## Push URL… (Remotes…): where pushes to `remote_name` go, empty while they
## go to the fetch URL; saving it empty clears it.
func edit_push_url(remote_name: String) -> void:
	var remote: Dictionary = remote_info(remote_name)
	var current: String = String(remote.get("push_url", "")) if has_push_url(remote) else ""
	_begin_form("remote_push_url", "Push URL", "Save", func(values: Dictionary) -> void:
		var url: String = String(values["url"]).strip_edges()
		if url == current:
			return
		var doing: String = tr("Clearing the push URL of %s") % remote_name if url.is_empty() \
				else tr("Updating %s") % remote_name
		_track(session.set_remote_push_url(remote_name, url), doing))
	_form.add_note(tr("Empty: pushes go to the fetch URL."))
	_form.add_line("url", "URL", current, false, String(remote.get("fetch_url", "")))
	_form.open()


func rename_remote(remote_name: String) -> void:
	_begin_form("remote_rename", "Rename remote", "Rename", func(values: Dictionary) -> void:
		var new: String = String(values["name"])
		if new != remote_name:
			_track(session.rename_remote(remote_name, new), tr("Renaming %s") % remote_name, "",
					func(ok: bool) -> void:
						if ok:
							remote_renamed.emit(remote_name, new)))
	_form.add_note(tr("Renaming %s; branches that follow it keep following it.") % remote_name)
	_form.add_line("name", "New name", remote_name, true)
	_form.validator = _check_remote.bind(remote_name, false)
	_form.open()


func remove_remote(remote_name: String) -> void:
	var question: FormDialog = _question("Remove remote", "Remove", &"Remove",
			func() -> void: _track(session.remove_remote(remote_name), tr("Removing %s") % remote_name), true)
	# Local branches that follow it stop following it.
	var following: int = 0
	for ref: Dictionary in session.branch_refs():
		if String(ref["kind"]) == "branch" and String(ref["upstream"]).begins_with(remote_name + "/"):
			following += 1
	question.add_subject(&"GitRemote", remote_name, [{"text": tr("1 branch follows it") if following == 1
			else tr("%d branches follow it") % following}] if following > 0 else [])
	question.add_note("Its remote-tracking branches go; nothing changes on the remote.")
	question.open()


func _check_remote(values: Dictionary, current: String, needs_url: bool) -> String:
	var remote_name: String = String(values.get("name", ""))
	if remote_name.is_empty() or remote_name.contains(" ") or Core.ref_name_error(remote_name) != "":
		return tr("Enter a name without spaces, like origin or upstream.")
	if remote_name != current and remote_name in session.remotes():
		return tr("A remote named %s already exists.") % remote_name
	if needs_url and String(values.get("url", "")).is_empty():
		return tr("Enter a URL.")
	return ""


# --- Merges (UX.md Merge with preview) --------------------------------------

## Opens the merge dialog for `target` (a branch, remote branch or tag by
## full name, or a commit), shown as `shown` (see `MergeDialog`).
func merge_into_current(target: String, shown: String = "") -> void:
	_when_worktree_clear(func() -> void:
		_merge_origin = Actions.origin()
		_merge_dialog.open(target, shown))


## The merge dialog (for tests and screenshots).
func merge_dialog() -> MergeDialog:
	return _merge_dialog


## Opens the merge dialog to land worktree `path` (Land…): its branch into
## another local branch, then its delete.
func land_worktree(path: String) -> void:
	when_clear("worktrees", PackedStringArray([path]), func() -> void:
		# As of now: the question before may have saved files.
		var land: Dictionary = session.land_info(path)
		if String(land.get("block", "none")).is_empty():
			_merge_origin = Actions.origin()
			_merge_dialog.open_land(land))


## The dialog's Land: asks about unsaved edits where it writes, then hands it
## to the tab.
func _start_land(land: Dictionary, target: String, strategy: String, message: String, shelving: bool,
		parts: PackedStringArray) -> void:
	var path: String = String(land["path"])
	var site: String = String(_merge_dialog.land_site().get("path", ""))
	var spec: Dictionary = {"path": path, "branch": String(land["branch"]), "target": target, "site": site,
		"mode": String(MERGE_MODES[strategy]), "message": message, "shelve": shelving, "parts": parts,
		"changed": int(land["changed"]), "commits": _merged_subjects()}
	var written: PackedStringArray = PackedStringArray([path])
	if not site.is_empty():
		written.append(site)
	when_clear("worktrees", written, func() -> void: land_requested.emit(spec))


## Lands a worktree as `spec` says: `{path, branch, target, mode, message,
## shelve, parts, changed, commits}` (see `RepoSession.land`; `commits` are
## the merged ones' subjects). `then` gets `RepoSession.landed`, or {} when
## it failed.
func run_land(spec: Dictionary, then: Callable) -> int:
	var path: String = String(spec["path"])
	var parts: PackedStringArray = spec["parts"]
	if parts.has("folder"):
		# What Try again repeats when git could not delete the folder.
		_worktree_deletes[path.replace("\\", "/")] = {"force": int(spec["changed"]) > 0, "branch": "", "shelve": true}
	var job: int = session.land(path, String(spec["target"]), String(spec["mode"]), String(spec["message"]),
			bool(spec["shelve"]), parts)
	return _track(job, tr("Landing %s") % String(spec["branch"]), "", func(ok: bool) -> void:
		var done: Dictionary = session.landed(job) if ok else {}
		if not done.is_empty() and String(done["stopped"]).is_empty():
			_show_landed(job, done)
		then.call(done))


## The toast of land `job`: what landed where, what went with it, what
## stayed (with why in Details) and Undo.
func _show_landed(job: int, done: Dictionary) -> void:
	var folders: PackedStringArray = done["folders"]
	var names: Array[Dictionary] = [{"icon": &"GitMerge", "text": "%s → %s" % [done["branch"], done["target"]]}]
	for path: String in folders:
		names.append({"icon": &"GitWorktree", "text": _folder_name(path)})
	for remote: String in PackedStringArray(done["remotes"]):
		names.append(remote_name_row(remote))
	var gone: bool = names.size() > 1
	_show_cleaned_up(job, tr("Landed and deleted") if gone else tr("Landed"), names, folders,
			undo_land if bool(done["moved"]) else Callable(), done["failed"])


## Takes back the newest land, but for its folder.
func undo_land() -> void:
	_track(session.undo_land(), "Restoring", "Restored")


## The subjects of the commits the merge dialog lists.
func _merged_subjects() -> PackedStringArray:
	var subjects: PackedStringArray = PackedStringArray()
	for commit: Dictionary in _merge_dialog.preview().get("commits", []):
		subjects.append(String(commit["subject"]))
	return subjects


## Shows Changes with a message for the squash of `shown` (its commits'
## `subjects`) into `into` staged there.
func suggest_squash(subjects: PackedStringArray, shown: String, into: String) -> void:
	var summary: String = subjects[0] if subjects.size() == 1 else "Squash %s into %s" % [shown, into]
	var body: String = "" if subjects.size() == 1 else "\n".join(Array(subjects).map(func(s: String) -> String: return "* " + s))
	message_suggested.emit(summary, body)
	changes_requested.emit(false)


## Starts what the merge dialog chose: `strategy` `merge` (always a merge
## commit), `squash`, `ff` (fast-forward only) or `rebase` (the current
## branch onto `target`); local changes go on a shelf first when
## `shelve_first`.
func _start_merge(target: String, shown: String, strategy: String, message: String, shelve_first: bool) -> void:
	if strategy == "rebase":
		var rebase_job: int = session.rebase(target, shelve_first)
		if rebase_job >= 0:
			_merges[rebase_job] = {"target": target, "shown": shown, "mode": "rebase", "commits": PackedStringArray()}
		_track(rebase_job, tr("Rebasing onto %s") % shown, "", Callable(), _merge_origin)
		return
	var mode: String = MERGE_MODES.get(strategy, "default")
	var job: int = session.merge(target, mode, message, shelve_first)
	if job >= 0:
		_merges[job] = {"target": target, "shown": shown, "mode": mode, "commits": _merged_subjects()}
	_track(job, tr("Merging %s") % shown, "", Callable(), _merge_origin)


## An icon sized for a form line.
func _form_icon(icon: StringName) -> TextureRect:
	var rect: TextureRect = TextureRect.new()
	var side: float = float(_form.get_theme_constant(&"icon_size", FormDialog.THEME_TYPE))
	rect.texture = AppTheme.icon(icon)
	rect.custom_minimum_size = Vector2(side, side)
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	rect.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	rect.pivot_offset = Vector2(side, side) / 2.0
	return rect


## "just now", "5 min ago", "3 h ago", "2 d ago".
static func ago(seconds: int) -> String:
	if seconds < 60:
		return TranslationServer.translate("just now")
	if seconds < 3600:
		return TranslationServer.translate("%d min ago") % floori(seconds / 60.0)
	if seconds < 86400:
		return TranslationServer.translate("%d h ago") % floori(seconds / 3600.0)
	return TranslationServer.translate("%d d ago") % floori(seconds / 86400.0)


## "1 file", "3 files".
func _files(n: int) -> String:
	return tr("1 file") if n == 1 else tr("%d files") % n


## "1 commit", "3 commits".
func _commits(n: int) -> String:
	return tr("1 commit") if n == 1 else tr("%d commits") % n


# --- Operations in progress (UX.md Operation banner) ------------------------

## Finishes the operation once no conflict is left: commits a merge or
## cherry-pick with `summary` and `body` (git's message when empty), or
## continues a rebase.
func continue_operation(summary: String = "", body: String = "") -> int:
	return _when_worktree_clear(func() -> int:
		return _track(session.continue_operation(summary, body), "Continuing"))


func skip_operation() -> int:
	return _when_worktree_clear(func() -> int: return _track(session.skip_operation(), "Skipping the commit"))


# --- Conflicts (UX.md Conflict resolver) ------------------------------------

## Resolves block `block` of conflicted `path` (`ours`, `theirs`,
## `ours_theirs`, `theirs_ours`).
func resolve_block(path: String, block: int, choice: String) -> int:
	return _track(session.resolve_block(path, block, choice), tr("Resolving %s") % path.get_file())


## Resolves conflicted `path` whole (`ours`, `theirs`, `keep`, `delete`).
func resolve_file(path: String, choice: String) -> int:
	return _track(session.resolve_file(path, choice), tr("Resolving %s") % path.get_file())


func undo_block_choice() -> int:
	return _track(session.undo_block_choice(), "Undoing the choice")


func reopen_conflicts(path: String) -> void:
	var question: FormDialog = _question("Reopen conflicts", "Reopen", &"GitConflict", func() -> void:
			_track(session.reopen_conflicts(path), tr("Reopening %s") % path.get_file()), true)
	question.add_subject(&"FileConflict", path.get_file(), [{"text": tr("Resolution lost"), "tone": &"error"}],
			"", "", path)
	question.open()


## Recreates the conflicts of `path` with the base between the markers.
func recreate_with_base(path: String) -> void:
	var question: FormDialog = _question("Show the base", "Recreate", &"GitConflict", func() -> void:
			_track(session.recreate_conflicts_with_base(path), tr("Recreating %s") % path.get_file()), true)
	question.add_subject(&"FileConflict", path.get_file(), [{"text": tr("Edits since the merge lost"),
			"tone": &"error"}], "", "", path)
	question.open()


# --- History editing (UX.md History editing) ---------------------------------

## Runs history edit `action` (`reword`, `squash`, `move_up`,
## `move_down`, `drop`) on `commit` (`{hash, subject}`) of the current
## branch. Reword and Squash ask for the message; an edit that rewrites
## pushed commits, or many, asks first (`RepoSession.rewrite_check`).
func rewrite_commit(commit: Dictionary, action: String) -> void:
	var oid: String = String(commit.get("hash", ""))
	if bool(session.rewrite_check(oid, action).get("ok", false)):
		_when_worktree_clear(_rewrite_commit.bind(commit, action))


func _rewrite_commit(commit: Dictionary, action: String) -> void:
	var oid: String = String(commit.get("hash", ""))
	var check: Dictionary = session.rewrite_check(oid, action)
	if not bool(check.get("ok", false)):
		return
	var origin: Control = Actions.origin()
	if action in ["reword", "squash"]:
		_ask_rewrite_message(oid, action, check, origin)
	else:
		_confirm_rewrite(oid, action, check, String(commit.get("subject", "")), "", "", origin)


## The message dialog of Reword and Squash down, prefilled with the
## commit's message (Squash down: the one below's, then the commit's).
func _ask_rewrite_message(oid: String, action: String, check: Dictionary, origin: Control) -> void:
	var messages: Dictionary = session.rewrite_messages(oid)
	var summary: String = String(messages.get("summary", ""))
	var body: String = String(messages.get("body", ""))
	var subject: String = summary
	if action == "squash":
		var parts: PackedStringArray = PackedStringArray()
		for part: String in [String(messages.get("parent_body", "")), summary, body]:
			if not part.strip_edges().is_empty():
				parts.append(part.strip_edges())
		summary = String(messages.get("parent_summary", ""))
		body = "\n\n".join(parts)
	_ask_message(REWRITE_TITLES[action], REWRITE_OK[action], summary, body, func(new_summary: String, new_body: String) -> void:
		_confirm_rewrite(oid, action, check, subject, new_summary, new_body, origin))


## A commit message's form; OK runs `run(summary, body)`.
func _ask_message(title_text: String, ok_text: String, summary: String, body: String, run: Callable) -> void:
	_begin_form("rewrite", title_text, ok_text, func(values: Dictionary) -> void:
		run.call(String(values["summary"]), String(values["body"])))
	_form.add_line("summary", "Summary", summary)
	_form.add_text("body", "Description", body)
	_form.validator = func(values: Dictionary) -> String:
		return "Enter a summary." if String(values.get("summary", "")).strip_edges().is_empty() else ""
	_form.open()


## Asks first when the edit rewrites pushed commits or many; then runs it
## (`then(ok)` once it finishes).
func _confirm_rewrite(oid: String, action: String, check: Dictionary, subject: String, summary: String,
		body: String, origin: Control, then: Callable = Callable()) -> void:
	_confirm_rewrite_then(check, action, commit_name(oid, subject),
			func() -> void: _run_rewrite(oid, action, subject, summary, body, origin, then))


func _run_rewrite(oid: String, action: String, subject: String, summary: String, body: String,
		origin: Control, then: Callable = Callable()) -> void:
	var job: int = session.rewrite_history(oid, action, summary, body)
	if job >= 0:
		_rewrites[job] = action
	var shown: String = summary if not summary.is_empty() else subject
	var doing: String = tr(REWRITE_DOING.get(action, "Editing history")) % shown if not shown.is_empty() \
			else tr("Editing history")
	_track(job, doing, "", then, origin)


## Rewords `oid` with `summary` and `body`, typed in History's details: no
## dialog (a reword of many commits still asks first). Once done, `reworded`
## names the new commit and `then(ok)` runs.
func reword_inline(oid: String, summary: String, body: String, then: Callable = Callable()) -> void:
	var check: Dictionary = session.rewrite_check(oid, "reword")
	if not bool(check.get("ok", false)) or summary.strip_edges().is_empty():
		if then.is_valid():
			then.call(false)
		return
	var ended: Callable = func(ok: bool) -> void:
		var reworded_oid: String = String(session.undoable_commit().get("rewrite_oid", "")) if ok else ""
		if not reworded_oid.is_empty():
			reworded.emit(reworded_oid)
		if then.is_valid():
			then.call(ok)
	when_clear("worktree", PackedStringArray(), func() -> void:
		_confirm_rewrite(oid, "reword", check, summary, summary, body, Actions.origin(), ended),
	func() -> void:
		if then.is_valid():
			then.call(false))


## Absorb's preview of the ticked changes, or of `commit` (`{hash,
## subject}`) of the current branch; Absorb in it runs the edit.
func absorb(commit: Dictionary = {}) -> void:
	_when_worktree_clear(func() -> void:
		_absorb_dialog.open(String(commit.get("hash", "")), String(commit.get("subject", ""))))


func absorb_dialog() -> AbsorbDialog:
	return _absorb_dialog


## Apply patch… (APPLY_PATCH.md): `files` (dropped ones), or asks for them.
func apply_patch(files: PackedStringArray = PackedStringArray()) -> void:
	_apply_patch.feedback = feedback
	_apply_patch.start(files)


func apply_patch_flow() -> ApplyPatchFlow:
	return _apply_patch


func _run_absorb(oid: String, skipped: PackedStringArray) -> void:
	# Pushed commits take changes when ticked in the preview.
	var job: int = session.absorb(oid, true, skipped)
	if job >= 0:
		_rewrites[job] = "absorb"
	var subject: String = _absorb_dialog.subject()
	var doing: String = tr(REWRITE_DOING["absorb"]) % ShortHash.subject(subject, oid) if not oid.is_empty() 			else tr("Absorbing changes")
	_track(job, doing, "", Callable(), Actions.origin())


## Folds the ticked changes into `commit` (`{hash, subject}`) at once,
## asking first when later commits would conflict (checked in memory
## first), or when that rewrites pushed commits or many.
func fold_in(commit: Dictionary) -> void:
	_when_worktree_clear(_fold_in.bind(commit))


func _fold_in(commit: Dictionary) -> void:
	var oid: String = String(commit.get("hash", ""))
	var check: Dictionary = session.rewrite_check(oid, "drop")
	if _fold_checking or not bool(check.get("ok", false)) or not session.absorb_block_reason().is_empty():
		return
	var subject: String = String(commit.get("subject", ""))
	var origin: Control = Actions.origin()
	var run: Callable = func() -> void:
		var job: int = session.fold_in(oid)
		if job >= 0:
			_rewrites[job] = "fold_in"
		_track(job, tr(REWRITE_DOING["fold_in"]) % ShortHash.subject(subject, oid), "", Callable(), origin)
	var conflicts: Array = []
	if session.load_fold_in_check(oid) >= 0:
		_fold_checking = true
		await session.fold_in_check_ready
		_fold_checking = false
		var found: Variant = session.fold_in_check(oid)
		if found is Array:
			conflicts = found
	if conflicts.is_empty():
		_confirm_rewrite_then(check, "fold_in", commit_name(oid, subject), run)
		return
	ask_fold_in_anyway(commit_name(oid, subject), check, conflicts, run)


## Fold in's question when later commits (`conflicts`, `{oid, subject}`)
## would conflict: Fold in anyway runs `run`.
func ask_fold_in_anyway(shown: String, check: Dictionary, conflicts: Array, run: Callable) -> void:
	var question: FormDialog = _question(REWRITE_TITLES["fold_in"], "Fold in anyway", REWRITE_ICONS["fold_in"], run)
	var facts: Array = [{"text": fold_in_conflict_text(conflicts), "tone": &"warning"}]
	facts.append_array(_rewrite_facts(check))
	question.add_subject(&"GitCommit", shown, facts)
	if int(check.get("pushed", 0)) > 0:
		question.add_note("Needs a force push.")
	question.open()


## "Conflicts with “Polish”." for Fold in's question: the later commits
## (`{oid, subject}`, newest first) folding in would conflict with.
func fold_in_conflict_text(conflicts: Array) -> String:
	var names: PackedStringArray = PackedStringArray()
	for commit: Dictionary in conflicts:
		names.append(ShortHash.subject(String(commit["subject"]), String(commit["oid"])))
	if names.size() == 1:
		return tr("Conflicts with %s") % names[0]
	if names.size() == 2:
		return tr("Conflicts with %s and %s") % [names[1], names[0]]
	return tr("Conflicts with %d later commits") % names.size()


## Why a history edit cannot run (English), by its check's `reason`.
static func rewrite_block(reason: String) -> String:
	return REWRITE_BLOCKS.get(reason, "Cannot edit this commit")


## The hashes of `commits` (`{hash}`), in their order.
static func oids_of(commits: Array[Dictionary]) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for commit: Dictionary in commits:
		out.append(String(commit["hash"]))
	return out


## Moves `commits` (`{hash, subject}`, newest first) of the current branch
## `above` or `below` commit `target`, or squashes them `into` it, as one
## history edit. A squash asks for the message. It asks first when a commit
## would conflict (checked in memory), or when it rewrites pushed commits
## or many.
func arrange_commits(commits: Array[Dictionary], place: String, target: Dictionary) -> void:
	var allowed: Dictionary = session.arrange_check(RepoOps.oids_of(commits), place, String(target["hash"]))
	if bool(allowed.get("ok", false)):
		_when_worktree_clear(_arrange_commits.bind(commits, place, target))


func _arrange_commits(commits: Array[Dictionary], place: String, target: Dictionary) -> void:
	var oids: PackedStringArray = RepoOps.oids_of(commits)
	var onto: String = String(target["hash"])
	if _arrange_checking or not bool(session.arrange_check(oids, place, onto).get("ok", false)):
		return
	var action: String = "squash_into" if place == "into" else "move"
	var shown: String = _commits(commits.size())
	if commits.size() == 1:
		shown = RepoOps.commit_name(oids[0], String(commits[0]["subject"]))
	var origin: Control = Actions.origin()
	var found: Dictionary = {}
	if session.load_arrange_check(oids, place, onto) >= 0:
		_arrange_checking = true
		await session.arrange_check_ready
		_arrange_checking = false
		found = session.arrange_result(oids, place, onto)
	# History can have moved on while it was checked.
	var check: Dictionary = session.arrange_check(oids, place, onto)
	if not bool(check.get("ok", false)):
		return
	if bool(found.get("cancels_out", false)):
		notice.emit("These commits cancel out", "Drop them instead.")
		return
	var run: Callable = func(summary: String, body: String) -> void:
		var job: int = session.arrange_history(oids, place, onto, summary, body)
		if job >= 0:
			_rewrites[job] = action
		_track(job, tr(REWRITE_DOING[action]) % (("“%s”" % shown) if commits.size() == 1 else shown), "",
				func(ok: bool) -> void:
					var moved: String = String(session.undoable_commit().get("rewrite_oid", "")) if ok else ""
					if not moved.is_empty():
						reworded.emit(moved), origin)
	var stop: Dictionary = found.get("stop", {})
	if not stop.is_empty():
		ask_arrange_anyway(shown, check, action, stop, func() -> void:
			if action == "squash_into":
				_ask_squash_message(oids, onto, run)
			else:
				run.call("", ""))
	elif action == "squash_into":
		_ask_squash_message(oids, onto, func(summary: String, body: String) -> void:
			_confirm_rewrite_then(check, action, shown, run.bind(summary, body)))
	else:
		_confirm_rewrite_then(check, action, shown, run.bind("", ""))


## The question before a move or squash whose replay stops at `stop` (`{oid,
## subject, conflicts}`): Move anyway or Squash anyway runs `run`.
func ask_arrange_anyway(shown: String, check: Dictionary, action: String, stop: Dictionary, run: Callable) -> void:
	var question: FormDialog = _question(REWRITE_TITLES[action], ARRANGE_ANYWAY[action], REWRITE_ICONS[action], run)
	question.add_subject(&"GitCommit", shown, _rewrite_facts(check))
	var paths: PackedStringArray = PackedStringArray()
	for conflict: Dictionary in stop["conflicts"]:
		paths.append(String(conflict["path"]))
	var files: String = paths[0].get_file() if paths.size() == 1 else _files(paths.size())
	question.add_subject(&"GitCommit", tr("Stops at “%s”") % RepoOps.commit_name(
			String(stop["oid"]), String(stop["subject"])),
			[{"text": tr("Conflicts in %s") % files, "tone": &"warning", "tip": "\n".join(paths)}])
	if int(check.get("pushed", 0)) > 0:
		question.add_note("Needs a force push.")
	question.open()


## The message of commits squashed into `onto`, starting from its own.
func _ask_squash_message(oids: PackedStringArray, onto: String, run: Callable) -> void:
	var message: Dictionary = session.squash_message(oids, onto)
	_ask_message(REWRITE_TITLES["squash_into"], REWRITE_OK["squash_into"], String(message.get("summary", "")),
			String(message.get("body", "")), run)


## Runs `run` with branch `branch` (short name) checked out here, switching to
## it first when it is not (local changes ask as any switch does). A
## cancelled or failed switch runs nothing.
func on_branch(branch: String, run: Callable) -> void:
	if session.current_branch() == branch:
		run.call()
		return
	_switch_then = func(ok: bool) -> void:
		if ok:
			when_on_branch(branch, run)
	checkout_branch(branch)


## Runs `run` once `branch` shows as the current branch (a switch just ended,
## or its worktree just opened).
func when_on_branch(branch: String, run: Callable) -> void:
	var until: int = Time.get_ticks_msec() + BRANCH_WAIT_MSEC
	while session != null and session.current_branch() != branch:
		if Time.get_ticks_msec() > until:
			return
		await get_tree().create_timer(0.03).timeout
	if session != null:
		run.call()


## Runs `run`, asking first when `check` (`RepoSession.rewrite_check`) says
## so; the question names the commit as `shown`.
func _confirm_rewrite_then(check: Dictionary, action: String, shown: String, run: Callable) -> void:
	if not bool(check.get("confirm", false)):
		run.call()
		return
	ask_rewrite(check, action, shown, run)


## A history rewrite's question (`action` as in `REWRITE_TITLES`) about
## the commit shown as `shown`, with `check`'s counts; OK runs `run`.
func ask_rewrite(check: Dictionary, action: String, shown: String, run: Callable) -> void:
	var question: FormDialog = _question(REWRITE_TITLES.get(action, "Edit history"), REWRITE_OK.get(action, "Rewrite"),
			REWRITE_ICONS.get(action, &""), run, action == "drop")
	question.add_subject(&"GitCommit", shown, _rewrite_facts(check))
	if int(check.get("pushed", 0)) > 0:
		question.add_note("Needs a force push.")
	question.open()


## A rewrite question's facts: how many commits it rewrites, how many of
## them are pushed.
func _rewrite_facts(check: Dictionary) -> Array:
	var facts: Array = [{"text": tr("%s rewritten") % _commits(int(check.get("commits", 0)))}]
	var pushed: int = int(check.get("pushed", 0))
	if pushed > 0:
		facts.append({"text": tr("%d pushed") % pushed, "tone": &"warning"})
	return facts


# --- Undo commit (UX.md Undo commit strip) ----------------------------------

## Undoes the commit the strip offers: its changes become local changes.
## A merge commit asks first: keep the merged changes, or remove the merge.
## After a rebase, history edit or reset made here, the branch goes back
## to before it.
func undo_commit() -> void:
	var commit: Dictionary = session.undoable_commit()
	if commit.is_empty():
		return
	# A run of commit groups goes back whole, its groups as they were.
	if not session.group_run_undo().is_empty():
		_track(session.undo_commit_groups(), "Undoing the commits", "", Callable(), Actions.origin())
		return
	var run: String = String(commit.get("run", ""))
	if not String(commit.get("rebase_onto", "")).is_empty() or not run.is_empty():
		var doing: String = "Undoing the rebase"
		if not String(commit.get("reset", "")).is_empty():
			doing = "Undoing the reset"
		elif run == "revert":
			doing = "Undoing the reverts"
		elif run == "cherry_pick":
			doing = "Undoing the cherry-picks"
		when_clear("undo_rebase", PackedStringArray(), func() -> void:
			_track(session.undo_rebase(), doing, "", Callable(), Actions.origin()))
		return
	if bool(commit["merge"]):
		_pending_undo = commit
		_undo_question.text = tr("Undo “%s”?") % String(commit["subject"])
		_undo_question.tooltip_text = String(commit["subject"])
		_set_choice_hint(_keep_merge_button, "Everything it merged becomes local changes")
		(_keep_merge_button.find_child("Icon", true, false) as TextureRect).modulate = \
				_form.get_theme_color(FileRowPainter.CODE_COLORS["M"], FileRowPainter.THEME_TYPE)
		_set_choice_hint(_remove_merge_button, tr("%s goes back to before it; the merged commits stay on their branch") % _here())
		_undo_merge.reset_size()
		_undo_merge.popup_centered(Vector2i(_form.get_theme_constant(&"width", FormDialog.THEME_TYPE), 0))
		_keep_merge_button.grab_focus()
		return
	_run_undo(commit, "keep_changes", Actions.origin())


func _answer_undo(mode: String) -> void:
	if _pending_undo.is_empty():
		return
	var commit: Dictionary = _pending_undo
	_pending_undo = {}
	if mode == "keep_changes":
		_run_undo(commit, mode, null)
	else:
		_when_worktree_clear(_run_undo.bind(commit, mode, null))


func _run_undo(commit: Dictionary, mode: String, origin: Control) -> void:
	_track(session.undo_commit(String(commit["oid"]), mode), "Undoing the commit", "", Callable(), origin)


# --- Commits and operations -------------------------------------------------

## `commits` (`{hash, subject}`, oldest first) onto the current branch.
func pick_commits(commits: Array[Dictionary]) -> void:
	if commits.size() == 1:
		cherry_pick(String(commits[0]["hash"]), String(commits[0]["subject"]))
	else:
		cherry_pick_commits(RepoOps.oids_of(commits))


func cherry_pick(oid: String, subject: String) -> void:
	_open_pick(PackedStringArray([oid]), subject if not subject.is_empty() else ShortHash.of(oid))


## Several commits at once (Compare's Commits tab), applied in the order
## given (oldest first); a conflict stops on that commit, and Continue
## applies the rest. Both open the merge dialog's cherry-pick mode.
func cherry_pick_commits(oids: PackedStringArray) -> void:
	_open_pick(oids, tr("%d commits") % oids.size())


func _open_pick(oids: PackedStringArray, shown: String) -> void:
	_when_worktree_clear(func() -> void:
		_merge_origin = Actions.origin()
		_merge_dialog.open_pick(oids, shown))


## Runs what the cherry-pick dialog chose. Leave in Changes with local
## changes on the same files asks first: they go on a shelf that stays.
func _start_pick(oids: PackedStringArray, shown: String, no_commit: bool, shelve_first: bool) -> void:
	var message: PackedStringArray = _picked_message(_merge_dialog.pick_check())
	var origin: Control = _merge_origin
	var run: Callable = func() -> void:
		var job: int = session.cherry_pick(oids, no_commit, shelve_first)
		if job >= 0:
			_merges[job] = {"mode": "pick", "no_commit": no_commit, "message": message}
		_track(job, tr("Cherry-picking %s") % shown, "", Callable(), origin)
	if no_commit and shelve_first:
		var overlap: PackedStringArray = _merge_dialog.pick_check().get("overlap", PackedStringArray())
		ask_shelve_first(overlap, run)
	else:
		run.call()


## The message offered after Leave in Changes, `[summary, body]`: one
## commit's own message, or the first subject with every subject listed;
## with Settings' Note the original commit, git's "(cherry picked from
## commit …)" lines after it.
func _picked_message(check: Dictionary) -> PackedStringArray:
	var picked: Array[Dictionary] = []
	var to_pick: PackedStringArray = check.get("to_pick", PackedStringArray())
	for row: Dictionary in check.get("rows", []):
		if to_pick.has(String(row["oid"])):
			picked.append(row)
	if picked.is_empty():
		return PackedStringArray(["", ""])
	var lines: PackedStringArray = PackedStringArray()
	if picked.size() == 1:
		var body: String = String(check.get("body", ""))
		if not body.is_empty():
			lines.append(body)
	else:
		var listed: PackedStringArray = PackedStringArray()
		for row: Dictionary in picked:
			listed.append("* " + String(row["subject"]))
		lines.append("\n".join(listed))
	if bool(Core.settings().get("cherry_pick_record_origin", false)):
		var notes: PackedStringArray = PackedStringArray()
		for row: Dictionary in picked:
			notes.append("(cherry picked from commit %s)" % String(row["oid"]))
		lines.append("\n".join(notes))
	return PackedStringArray([String(picked[0]["subject"]), "\n\n".join(lines)])


## Reverts `oid` on HEAD after asking: a new commit undoes its changes
## (git's message; Undo last commit takes it back). A conflict stops in the
## banner.
func revert(oid: String, subject: String) -> void:
	_when_worktree_clear(_ask_revert.bind(oid, subject))


func _ask_revert(oid: String, subject: String) -> void:
	var origin: Control = Actions.origin()
	var question: FormDialog = _question("Revert commit", "Revert", &"GitRevert", func() -> void:
			_track(session.revert(oid), tr("Reverting %s") % ShortHash.subject(subject, oid), "", Callable(), origin))
	question.add_subject(&"GitCommit", commit_name(oid, subject), [], "on (question)", _head_name())
	question.add_note("A new commit undoes it.")
	question.open()


## Several commits at once (Compare's Commits tab, oldest first), reverted
## newest first; a conflict stops on that commit and Continue reverts the
## rest. Undo takes back the whole run.
func revert_commits(oids: PackedStringArray) -> void:
	_when_worktree_clear(_ask_revert_commits.bind(oids))


func _ask_revert_commits(oids: PackedStringArray) -> void:
	var origin: Control = Actions.origin()
	var question: FormDialog = _question("Revert commits", "Revert", &"GitRevert", func() -> void:
			_track(session.revert_commits(oids), tr("Reverting %d commits") % oids.size(), "", Callable(), origin))
	question.add_subject(&"GitCommit", _commits(oids.size()), [], "on (question)", _head_name())
	question.add_note("New commits undo them, newest first.")
	question.open()


## Reset to here: opens the dialog for `commit` (`{hash, subject}`); its
## rows wait for the check of what moves (`RepoSession.load_reset_check`).
## Restores the refs to just before operation log entry `entry` (`what`
## names it), with Undo on its toast.
func restore_operation(entry: int, what: String) -> int:
	var shown: String = ShortHash.subject(what)
	var undo: Callable = func() -> void:
		when_clear("repository", PackedStringArray(), func() -> void:
			_track(session.undo_restore(), tr("Undoing the restore"), tr("Undid the restore")))
	return _track(session.restore_operation(entry), tr("Restoring to before %s") % shown,
			tr("Restored to before %s") % shown, Callable(), null, undo)


func reset_to(commit: Dictionary) -> void:
	var oid: String = String(commit.get("hash", ""))
	if oid.is_empty():
		return
	_pending_reset = {"hash": oid, "subject": String(commit.get("subject", "")), "origin": Actions.origin()}
	_reset_question.text = tr("Reset %s to “%s”?") % [_head_name(), String(commit.get("subject", ""))]
	_reset_question.tooltip_text = _reset_question.text
	_reset_facts.text = tr("Checking…")
	_reset_warning.hide()
	_reset_warning_row.hide()
	_set_choice_hint(_reset_rows["keep_staged"], tr("Their changes stay staged"))
	_set_choice_hint(_reset_rows["keep_changes"], tr("Their changes stay as local changes"))
	_set_choice_hint(_reset_rows["discard"], tr("Drops their changes; shelves local ones")
			if session.change_count() > 0 else tr("Drops their changes"))
	# The bin takes the deleted-file colour; the modified-file dot its own, as in Undo merge.
	var bin: TextureRect = _reset_rows["discard"].find_child("Icon", true, false) as TextureRect
	bin.texture = AppTheme.tintable_icon(&"Remove")
	bin.modulate = _form.get_theme_color(FileRowPainter.CODE_COLORS["D"], FileRowPainter.THEME_TYPE)
	(_reset_rows["keep_changes"].find_child("Icon", true, false) as TextureRect).modulate = \
			_form.get_theme_color(FileRowPainter.CODE_COLORS["M"], FileRowPainter.THEME_TYPE)
	# The warning icon takes the warning's colour.
	_reset_warning_icon.modulate = _reset_warning.get_theme_color(&"font_color", &"WarningLabel")
	for mode: String in _reset_rows:
		var row: Button = _reset_rows[mode]
		row.disabled = true
		row.tooltip_text += "\ngit reset " + RESET_FLAGS[mode]
	# A form's width: resizing to fit the check keeps it.
	_reset_dialog.min_size = Vector2i(_form.get_theme_constant(&"width", FormDialog.THEME_TYPE), 0)
	_reset_dialog.reset_size()
	_reset_dialog.popup_centered(_reset_dialog.min_size)
	if session.load_reset_check(oid) < 0:
		_reset_facts.text = tr("Cannot reset here now")


func _on_reset_check(target: String) -> void:
	if _pending_reset.is_empty() or target != String(_pending_reset["hash"]) or not _reset_dialog.visible:
		return
	var check: Dictionary = session.reset_check()
	if check.is_empty():
		_reset_facts.text = tr("Could not read %s") % ShortHash.of(target)
		return
	var leaving: int = int(check["leaving"])
	var gaining: int = int(check["gaining"])
	var pushed: int = int(check["pushed"])
	var head: String = _head_name()
	if gaining == 0:
		_reset_facts.text = tr("%s leaves %s") % [head, _commits(leaving)]
	elif leaving == 0:
		_reset_facts.text = tr("%s moves forward %s") % [head, _commits(gaining)]
	else:
		_reset_facts.text = tr("%s leaves %s and gains %s") % [head, _commits(leaving), _commits(gaining)]
	_reset_warning.visible = pushed > 0
	_reset_warning_row.visible = pushed > 0
	if pushed == 1 and leaving > 1:
		_reset_warning.text = tr("1 is pushed; needs a force push")
	elif pushed < leaving:
		_reset_warning.text = tr("%d are pushed; needs a force push") % pushed
	elif leaving == 1:
		_reset_warning.text = tr("It is pushed; needs a force push")
	else:
		_reset_warning.text = tr("All are pushed; needs a force push")
	_reset_warning.tooltip_text = _reset_warning.text
	for row: Button in _reset_rows.values():
		row.disabled = false
	_reset_rows["keep_changes"].grab_focus()
	_reset_dialog.reset_size()
	_reset_dialog.move_to_center()


func _choose_reset(mode: String) -> void:
	_reset_dialog.hide()
	if _pending_reset.is_empty():
		return
	var entry: Dictionary = _pending_reset
	_pending_reset = {}
	var oid: String = String(entry["hash"])
	var subject: String = String(entry["subject"])
	var run: Callable = func() -> void:
		_track(session.reset_head(oid, mode, subject),
				tr("Resetting %s to %s") % [_head_name(), ShortHash.subject(subject, oid)], "", Callable(),
				entry.get("origin") as Control)
	if mode == "discard":
		_when_worktree_clear(run)
	else:
		run.call()


func _build_reset_dialog() -> void:
	_reset_dialog.title = "Reset to here"
	_hide_buttons(_reset_dialog)
	_reset_dialog.canceled.connect(func() -> void: _pending_reset = {})
	var box: VBoxContainer = VBoxContainer.new()
	_reset_question.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	box.add_child(_reset_question)
	_reset_facts.theme_type_variation = &"DimLabel"
	box.add_child(_reset_facts)
	_reset_warning.theme_type_variation = &"WarningLabel"
	_reset_warning.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_reset_warning.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_reset_warning_row.theme_type_variation = &"WarningRow"
	_reset_warning_icon.texture = AppTheme.tintable_icon(&"StatusWarning")
	_reset_warning_icon.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	_reset_warning_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_reset_warning_row.add_child(_reset_warning_icon)
	_reset_warning_row.add_child(_reset_warning)
	box.add_child(_reset_warning_row)
	for entry: Array in [["keep_staged", &"CommitIncluded", "Keep changes staged"],
			["keep_changes", &"FileModified", "Keep changes"], ["discard", &"Remove", "Discard everything"]]:
		var mode: String = entry[0]
		var row: Button = _choice_row(entry[1], entry[2])
		row.name = mode
		row.pressed.connect(_choose_reset.bind(mode))
		_reset_rows[mode] = row
		box.add_child(row)
	_reset_dialog.add_child(box)
	add_child(_reset_dialog)


## The current branch, or "HEAD" when detached.
func _head_name() -> String:
	var branch: String = session.current_branch()
	return branch if not branch.is_empty() else "HEAD"


func abort_operation() -> void:
	_when_worktree_clear(_ask_abort)


func _ask_abort() -> void:
	var info: Dictionary = session.operation_info()
	var head: String = _head_name()
	var other: String = String(info.get("other_name", ""))
	var other_oid: String = String(info.get("other_oid", ""))
	var resolved: int = int(info.get("resolved", 0))
	var facts: Array = [{"text": tr("Loses %s you resolved") % _files(resolved), "tone": &"error"}] if resolved > 0 else []
	var question: FormDialog = _question("Abort", "Abort", &"Close", func() -> void:
			_track(session.abort_operation(), "Aborting"), true)
	# What stops: "topic into main", "series (step 2 of 5)", a commit onto main.
	match session.operation():
		"merge":
			question.add_subject(&"GitMerge", other, facts, "into (question)", head)
		"rebase":
			var steps: int = int(info.get("steps", 0))
			if steps > 0:
				facts.push_front({"text": tr("Step %d of %d") % [int(info.get("step", 0)), steps]})
			question.add_subject(&"GitRebase", String(info.get("head_name", head)), facts)
		"cherry_pick":
			question.add_subject(&"GitCherryPick", commit_name(other_oid, other), facts, "onto (question)", head)
		"revert":
			question.add_subject(&"GitRevert", commit_name(other_oid, other), facts, "on (question)", head)
		_:
			var doing: String = String(session.badge().get("operation", ""))
			question.add_subject(&"GitConflict", tr(doing) if not doing.is_empty() else head, facts)
	question.add_note("Its changes are discarded.")
	question.open()


func copy_hash(oid: String) -> void:
	DisplayServer.clipboard_set(oid)
	if feedback != null and feedback.toasts != null:
		feedback.toasts.show_success(tr("Copied %s") % ShortHash.of(oid))


## Opens a file Open asked for (`RepoSession.version_ready`) in its default
## app. Tests replace it to record the paths instead.
static var opener: Callable = func(path: String) -> Error: return OS.shell_open(path)

## Asks where a patch goes: `func(file_name: String, folder: String,
## picked: Callable)`, calling `picked` with the chosen file. Empty uses the
## native save dialog; tests replace it.
static var patch_picker: Callable = Callable()


## Save as patch… (COMPARE.md Actions): asks where to save `file_name`,
## starting in the folder the last patch went to (first time: beside the
## repository), then `write` (`func(out: String) -> int`, a `save patch`
## job) writes it there. The toast offers Show in folder.
func save_patch(file_name: String, write: Callable) -> void:
	var folder: String = Core.last_patch_folder()
	if folder.is_empty() or not DirAccess.dir_exists_absolute(folder):
		folder = session.toplevel().get_base_dir()
	var origin: Control = Actions.origin()
	var picked: Callable = func(out: String) -> void: _write_patch(out, write, origin)
	if patch_picker.is_valid():
		patch_picker.call(file_name, folder, picked)
		return
	var dialog: FileDialog = FileDialog.new()
	dialog.use_native_dialog = true
	dialog.access = FileDialog.ACCESS_FILESYSTEM
	dialog.file_mode = FileDialog.FILE_MODE_SAVE_FILE
	dialog.title = tr("Save as patch")
	dialog.filters = PackedStringArray(["*.patch, *.diff ; " + tr("Patches")])
	dialog.current_dir = folder
	dialog.current_file = file_name
	dialog.file_selected.connect(picked)
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible:
			dialog.queue_free())
	add_child(dialog)
	dialog.popup_centered_ratio(0.6)


func _write_patch(out: String, write: Callable, origin: Control) -> void:
	Core.set_last_patch_folder(out.get_base_dir())
	var job: int = write.call(out)
	if feedback == null:
		return
	feedback.track(session, job, "Saving patch", "", origin, func(ok: bool) -> void:
		if ok and feedback.toasts != null:
			feedback.toasts.show_success(tr("Saved patch"), func() -> void: show_in_file_manager(out),
					"Show in folder"))


## Open (or Open in ▸'s app, `how`: see `OpenWith.open_path`) on `side` of
## the file `slot` shows: the working copy, or a version written to the cache.
func open_version_with(slot: String, how: Dictionary, side: String = "shown") -> void:
	var file: String = String(OpenWith.target.call()).get_file() if OpenWith.target.is_valid() else ""
	_follow_open(session.open_version(slot, side), how, file)


## Opens the file at `url` on the repository's SSH host with `how`, through
## a copy on this computer (docs/SSH.md, Opening files in apps).
func open_host_file(url: String, how: Dictionary) -> void:
	if session != null:
		_follow_open(session.open_host_file(url), how, url.get_file())


## A file coming from an SSH host shows its progress once it takes a moment.
func _follow_open(job: int, how: Dictionary, file: String) -> void:
	if job < 0:
		return
	_opens[job] = {"how": how, "toast": null}
	if session.is_ssh():
		get_tree().create_timer(OPEN_TOAST_SECONDS).timeout.connect(_show_opening.bind(job, file))


func _show_opening(job: int, file: String) -> void:
	if _opens.has(job) and feedback != null and feedback.toasts != null:
		_opens[job]["toast"] = feedback.toasts.show_progress((tr("Opening %s") % file).strip_edges() + "…", func() -> void:
			session.cancel_job(job)
			_opens.erase(job))


## Forgets open job `job` with its toast; returns how it opens.
func _end_open(job: int) -> Dictionary:
	var open: Dictionary = _opens.get(job, {})
	_opens.erase(job)
	if open.get("toast") != null and is_instance_valid(open["toast"]):
		feedback.toasts.finish_progress(open["toast"] as PanelContainer)
	return open.get("how", {})


func _on_version_ready(job: int, path: String, error: Dictionary) -> void:
	# Cancelled as it arrived, or another view's.
	if not _opens.has(job):
		return
	var how: Dictionary = _end_open(job)
	if path.is_empty():
		notice.emit("Cannot open the file", String(error.get("stderr", "")).strip_edges())
		return
	var result: Error = OpenWith.open_path(path, how)
	if result != OK:
		notice.emit("Cannot open the file", error_string(result))


## Opens a terminal in `path` (this worktree when empty).
func open_terminal(path: String = "") -> void:
	var error: String = Core.open_terminal(path if not path.is_empty() else session.toplevel())
	if not error.is_empty():
		notice.emit("Cannot open a terminal", L10n.launch_error(error))


## Shows `path` (this worktree when empty) in the system's file manager.
func show_in_file_manager(path: String = "") -> void:
	var error: Error = OS.shell_show_in_file_manager(path if not path.is_empty() else session.toplevel())
	if error != OK:
		notice.emit("Cannot open the file manager", error_string(error))


# --- Worktrees ------------------------------------------------------------------

## The New worktree dialog (UX.md New task): one branch field whose rows
## (`WorktreeBranchList`) create a branch from the From base, or check out a
## local or remote branch; the folder as a preview line that follows the
## branch (✎ edits it, the folder button picks one; a taken folder gets
## `-2`…); and Run setup when the repository has one. `branch` and `base`
## (unless "") fill in the name and the base; a commit's hash shows short.
## `shelf_to_restore` (unless "") is a shelf to restore in the new worktree once
## it is made, before its setup (Restore in new worktree).
func new_worktree(branch: String = "", base: String = "", shelf_to_restore: String = "") -> void:
	_restore_after = shelf_to_restore
	_folder_edited = false
	_folder_parent = ""
	_base = base if not base.is_empty() else session.default_base()
	if _base.is_empty():
		_base = session.current_branch() if not session.current_branch().is_empty() else "HEAD"
	_begin_form("task", "New worktree", "Create", _create_worktree)
	var prefix: String = String(Core.settings()["branch_prefix"])
	var name_line: LineEdit = _form.add_line("name", "Branch", branch if not branch.is_empty() else prefix, true)
	name_line.gui_input.connect(_on_name_input)
	_branch_list = WorktreeBranchList.new()
	_branch_list.session = session
	_branch_list.choice_changed.connect(_on_worktree_choice)
	_branch_list.activated.connect(func() -> void: _form.submit())
	_form.add_control("matches", "", _branch_list)
	_base_button = Button.new()
	_base_button.icon = AppTheme.ARROW_DOWN
	_base_button.icon_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_base_button.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_base_button.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_base_button.clip_text = true
	_base_button.text = _base_label(_base)
	_base_button.tooltip_text = tr("Where the new branch starts")
	_base_button.pressed.connect(func() -> void: _base_popover.open_below(_base_button, _base))
	_form.add_control("base", "From", _base_button)
	_form.add_folder("folder", "Folder", "", "", _pick_task_folder)
	_form.set_browsable("folder", not session.is_ssh())
	_form.set_field_visible("folder", false)
	_form.add_control("folder_preview", "Folder", _folder_preview())
	var setup: Dictionary = session.worktree_setup()
	var summary: String = _setup_summary(setup)
	if not summary.is_empty():
		var check: CheckBox = _form.add_check("setup", "", true)
		check.text = tr("Run setup: %s") % summary
		check.tooltip_text = check.text
		check.clip_text = true
		check.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_form.validator = _check_new_worktree
	_branch_list.show_for(_typed_name(_form.values()))
	_form.open()
	# Typing goes after the prefix instead of replacing it.
	name_line.deselect()
	name_line.caret_column = name_line.text.length()


## The folder preview: the folder, then ✎ (type it) and the folder button.
func _folder_preview() -> HBoxContainer:
	var row: HBoxContainer = HBoxContainer.new()
	_folder_label = Label.new()
	_folder_label.theme_type_variation = &"DimLabel"
	_folder_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_folder_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_folder_label.clip_text = true
	_folder_label.mouse_filter = Control.MOUSE_FILTER_PASS
	# Its text starts where the fields' texts above do.
	var inset: StyleBoxEmpty = StyleBoxEmpty.new()
	inset.content_margin_left = _form.get_theme_stylebox(&"normal", &"LineEdit").get_margin(SIDE_LEFT)
	_folder_label.add_theme_stylebox_override(&"normal", inset)
	row.add_child(_folder_label)
	_folder_buttons = HBoxContainer.new()
	row.add_child(_folder_buttons)
	var edit: Button = Button.new()
	edit.icon = AppTheme.icon(&"Rename")
	edit.theme_type_variation = &"ToolbarButton"
	edit.tooltip_text = tr("Edit the folder")
	edit.focus_mode = Control.FOCUS_NONE
	edit.pressed.connect(_edit_task_folder)
	_folder_buttons.add_child(edit)
	var browse: Button = Button.new()
	browse.icon = AppTheme.icon(&"Folder")
	browse.theme_type_variation = &"ToolbarButton"
	browse.tooltip_text = tr("Choose a folder")
	browse.focus_mode = Control.FOCUS_NONE
	browse.pressed.connect(func() -> void: _form.browse_folder("folder"))
	browse.visible = not session.is_ssh()
	_folder_buttons.add_child(browse)
	return row


## ✎: the folder becomes a field, starting from the preview's folder.
func _edit_task_folder() -> void:
	var line: LineEdit = _form.field("folder") as LineEdit
	if not _folder_edited:
		line.text = _shown_folder(_task_folder(_worktree_branch()))
	_folder_edited = true
	_form.set_field_visible("folder", true)
	line.grab_focus()
	line.caret_column = line.text.length()
	_show_task_folder()


## The branch the worktree will have: the chosen row's, else the typed name
## (Move…: the moved worktree's branch).
func _worktree_branch() -> String:
	if _form_kind == "move_worktree":
		return _move_branch
	var choice: Dictionary = _branch_list.choice()
	return String(choice["branch"]) if not choice.is_empty() else _typed_name(_form.values())


## Where the worktree is asked to go (the core takes `-2`… when it is taken).
func _asked_folder() -> String:
	if _folder_edited:
		return _folder_path(String(_form.values().get("folder", "")))
	return _task_folder(_worktree_branch())


## The preview line: the folder the worktree goes in, and why it has a
## number when the asked one is taken. While the folder is typed, it shows
## only then, or (Move…) that the folder is the worktree's own.
func _show_task_folder() -> void:
	var asked: String = _asked_folder()
	var free: String = Core.free_worktree_path(asked) if not asked.is_empty() else ""
	# Move…'s worktree does not take its own folder.
	var here: bool = _form_kind == "move_worktree" and not asked.is_empty() and Paths.same(asked, _move_from)
	if here:
		free = asked
	var taken: bool = not asked.is_empty() and not Paths.same(free, asked)
	_folder_buttons.visible = not _folder_edited
	# While typed, the field above has the label; this line only says it is
	# taken, or already here.
	_form.set_field_label("folder_preview", "" if _folder_edited else "Folder")
	_form.set_field_visible("folder_preview", not _folder_edited or taken or here)
	if here and _folder_edited:
		_folder_label.text = tr("Already here")
		_folder_label.tooltip_text = asked
		return
	if asked.is_empty():
		_folder_label.text = tr("a folder named after the branch")
	elif taken:
		_folder_label.text = "%s  ·  %s" % [_shown_folder(free), tr("%s is taken") % asked.get_file()]
		_folder_label.tooltip_text = free + "\n" + tr("%s is taken") % asked
		return
	else:
		_folder_label.text = _shown_folder(free)
	_folder_label.tooltip_text = free


## Up and Down in the branch field move through its rows.
func _on_name_input(event: InputEvent) -> void:
	if event.is_action_pressed("ui_down", true, true):
		_branch_list.move(1)
	elif event.is_action_pressed("ui_up", true, true):
		_branch_list.move(-1)
	elif event.is_action_pressed("ui_page_down", true, true):
		_branch_list.move(5)
	elif event.is_action_pressed("ui_page_up", true, true):
		_branch_list.move(-5)
	else:
		return
	(_form.field("name") as LineEdit).accept_event()


## The chosen row changed: From shows only for a new branch, and the folder
## follows the branch.
func _on_worktree_choice() -> void:
	var choice: Dictionary = _branch_list.choice()
	_form.set_field_visible("base", choice.is_empty() or String(choice["start"]) == "new")
	_show_task_folder()
	_form.revalidate()


func _on_base_chosen(base: String) -> void:
	_base = base
	_clear_commit_base()
	_base_button.text = _base_label(base)
	_form.revalidate()


## What the From button shows (for tests): its text, or a commit's subject
## and short hash.
func base_text() -> String:
	var parts: Node = _base_button.get_node_or_null(^"Commit") if _base_button != null else null
	if parts == null:
		return _base_button.text if _base_button != null else ""
	return "%s %s" % [(parts.get_child(0) as Label).text, (parts.get_child(1) as Label).text]


## From shows commit `oid` by name (Restore in new worktree…): the branch
## or tag at it (`prefer` first), else its subject with the short hash
## muted, never the bare hash; From stays the commit.
func _show_base_name(oid: String, subject: String, prefer: String) -> void:
	var ref_name: String = _ref_name_at(oid, prefer)
	if not ref_name.is_empty():
		_base_button.text = ref_name
	elif not subject.is_empty():
		_show_commit_base(subject, ShortHash.of(oid))


## The name of a branch or tag at commit `oid`: `prefer` when it is one,
## else the first local branch (A–Z), tag, then remote branch; "" for none.
func _ref_name_at(oid: String, prefer: String) -> String:
	var local: Array[String] = []
	var remote: Array[String] = []
	for ref: Dictionary in session.branch_refs():
		var short: String = String(ref["short_name"])
		if String(ref["commit"]) != oid or short.ends_with("/HEAD"):
			continue
		var is_local: bool = String(ref["kind"]) == "branch"
		if is_local and short == prefer:
			return short
		(local if is_local else remote).append(short)
	local.sort()
	if not local.is_empty():
		return local[0]
	for tag: Dictionary in session.tags():
		if String(tag["commit"]) == oid:
			return String(tag["name"])
	remote.sort()
	return remote[0] if not remote.is_empty() else ""


## The From button as a commit: its subject, then the short hash muted,
## left of the ▾.
func _show_commit_base(subject: String, short: String) -> void:
	_clear_commit_base()
	_base_button.text = subject
	_base_button.custom_minimum_size.y = _base_button.get_combined_minimum_size().y
	_base_button.text = ""
	var parts: HBoxContainer = HBoxContainer.new()
	parts.name = "Commit"
	parts.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parts.set_anchors_preset(Control.PRESET_FULL_RECT)
	var style: StyleBox = _base_button.get_theme_stylebox(&"normal")
	var arrow: float = float(AppTheme.ARROW_DOWN.get_width()) + float(_base_button.get_theme_constant(&"h_separation"))
	parts.offset_left = style.get_margin(SIDE_LEFT)
	parts.offset_right = -style.get_margin(SIDE_RIGHT) - arrow
	var title: Label = Label.new()
	title.text = subject
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	title.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	title.clip_text = true
	title.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	title.add_theme_color_override(&"font_color", _base_button.get_theme_color(&"font_color"))
	parts.add_child(title)
	var hash_label: Label = Label.new()
	hash_label.text = short
	hash_label.theme_type_variation = &"DimLabel"
	hash_label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	parts.add_child(hash_label)
	_base_button.add_child(parts)


func _clear_commit_base() -> void:
	var parts: Node = _base_button.get_node_or_null(^"Commit")
	if parts != null:
		_base_button.remove_child(parts)
		parts.queue_free()
		_base_button.custom_minimum_size.y = 0.0


## "copy .env*, .vscode/ · npm ci", or "" without a setup.
static func _setup_summary(setup: Dictionary) -> String:
	var parts: PackedStringArray = PackedStringArray()
	var copy: PackedStringArray = setup.get("copy", PackedStringArray())
	if not copy.is_empty():
		parts.append(TranslationServer.translate("copy %s") % ", ".join(copy))
	var command: String = String(setup.get("command", ""))
	if not command.is_empty():
		parts.append(command)
	return " · ".join(parts)


func _check_new_worktree(values: Dictionary) -> String:
	var choice: Dictionary = _branch_list.choice()
	var typed: String = _typed_name(values)
	if choice.is_empty():
		var local: Dictionary = _branch_ref("branch", typed)
		if not local.is_empty() and not String(local["worktree"]).is_empty():
			return tr("%s is checked out in %s.") % [typed, String(local["worktree"]).get_file()]
		if typed.is_empty():
			return tr("Type a branch name.")
		return tr("Choose a row.")
	if String(choice["start"]) == "new":
		var error: String = _check_branch_name({"name": String(choice["branch"])}, "")
		if not error.is_empty():
			return error
	var asked: String = _asked_folder()
	if asked.is_empty():
		return tr("Choose a folder.")
	return tr(Core.new_worktree_path_error(Core.free_worktree_path(asked)))


## `base` as the From button shows it: a commit's hash short.
static func _base_label(base: String) -> String:
	return ShortHash.of(base) if base.length() == 40 and base.is_valid_hex_number() else base


func _create_worktree(values: Dictionary) -> void:
	var choice: Dictionary = _branch_list.choice()
	_start_create({"branch": String(choice["branch"]), "start": String(choice["start"]), "base": _base,
		"upstream": String(choice["upstream"]), "path": _asked_folder()}, bool(values.get("setup", false)), null,
		_restore_after)


## Starts creating the worktree `spec` describes (see
## `RepoSession.create_worktree`); once created it shows, with a toast that
## offers Undo, and the setup runs when `setup` is set.
func _start_create(spec: Dictionary, setup: bool, origin: Control = null, shelf_to_restore: String = "") -> int:
	var job: int = session.create_worktree(spec)
	if job >= 0:
		_tasks[job] = {"setup": setup, "restore": shelf_to_restore}
	var start: String = String(spec["start"])
	var doing: String = tr("Creating the worktree %s") % String(spec["branch"]) if start == "new" \
			else tr("Checking out %s") % String(spec["upstream"] if start == "remote" else spec["branch"])
	return _track(job, doing, "", Callable(), origin)


## Opens branch `ref` (a menu's `{type, short, ...}`: a local or remote
## branch) in a new worktree at once (UX.md One click): at the template's
## folder (`-2`… when taken), with the setup. A branch it cannot check out
## there, or a folder the template cannot give, opens the dialog instead.
func open_in_new_worktree(ref: Dictionary, origin: Control = null) -> void:
	var spec: Dictionary = new_worktree_spec(ref)
	var short: String = String(ref.get("short", ""))
	var shown: String = String(spec.get("branch", WorktreeBranchList.local_name(short, session.remotes())
			if String(ref.get("type", "")) == "remote" else short))
	var path: String = session.worktree_path_for(shown) if not spec.is_empty() else ""
	if path.is_empty() or not Core.new_worktree_path_error(Core.free_worktree_path(path)).is_empty():
		new_worktree(shown)
		return
	spec["path"] = path
	_start_create(spec, true, origin)


## What opening branch `ref` in a new worktree creates (`{branch, start,
## upstream}`, see `RepoSession.create_worktree`): its local branch checked
## out, or for a remote branch without one, a local branch tracking it.
## Empty when the local branch is checked out somewhere already.
func new_worktree_spec(ref: Dictionary) -> Dictionary:
	var short: String = String(ref.get("short", ""))
	var type: String = String(ref.get("type", ""))
	if session == null or short.is_empty() or not type in ["branch", "remote"] or short.ends_with("/HEAD"):
		return {}
	var branch: String = short if type == "branch" else WorktreeBranchList.local_name(short, session.remotes())
	if branch.is_empty():
		return {}
	var local: Dictionary = _branch_ref("branch", branch)
	if not local.is_empty():
		return {} if not String(local["worktree"]).is_empty() else {"branch": branch, "start": "existing", "upstream": ""}
	if type == "branch":
		return {}
	return {"branch": branch, "start": "remote", "upstream": short}


## Restore in new worktree… (UX.md Shelves): New worktree with the branch
## named after `shelf` (the branch prefix, then its name as a branch name,
## `-2`… when taken) and From the commit it was made on; once the worktree
## is made, the shelf is restored there, then the setup runs. From shows
## that commit by name (`_show_base_name`).
## New worktree here… (History): New worktree from commit `oid`, its From
## shown by name like Restore in new worktree…'s (the current branch first).
func new_worktree_at(oid: String, subject: String) -> void:
	new_worktree("", oid)
	_show_base_name(oid, subject, session.current_branch())


func restore_shelf_in_new_worktree(shelf: Dictionary) -> void:
	var base: String = String(shelf.get("base", ""))
	new_worktree(shelf_branch_name(String(shelf["name"])), base, String(shelf["oid"]))
	if not base.is_empty():
		_show_base_name(base, String(shelf.get("base_subject", "")), String(shelf.get("branch", "")))


## The branch Restore in new worktree… suggests for a shelf called `shelf_name`.
func shelf_branch_name(shelf_name: String) -> String:
	var slug: String = ""
	for c: String in shelf_name.strip_edges().to_lower():
		var keep: bool = (c >= "a" and c <= "z") or (c >= "0" and c <= "9") or c in [".", "_", "/"] \
				or c.unicode_at(0) > 127
		slug += c if keep else "-"
	while slug.contains("--"):
		slug = slug.replace("--", "-")
	while slug.contains("//"):
		slug = slug.replace("//", "/")
	slug = slug.lstrip("-./").rstrip("-./")
	slug = slug.replace("..", ".").replace("/.", "/").replace(".lock", "-lock")
	if slug.is_empty():
		slug = "shelf"
	var wanted: String = String(Core.settings()["branch_prefix"]) + slug
	var taken: Dictionary[String, bool] = {}
	for ref: Dictionary in session.branch_refs():
		if String(ref["kind"]) == "branch":
			taken[String(ref["short_name"])] = true
	var out: String = wanted
	var n: int = 2
	while taken.has(out):
		out = "%s-%d" % [wanted, n]
		n += 1
	return out


## The New worktree form's follow-up for a shelf: restores `oid` in new
## worktree `made`, then runs the setup (`setup`) whatever came of it. The
## create's toast with Undo follows the restore; a failed restore keeps the
## worktree and the shelf.
func _restore_in_created(made: Dictionary, oid: String, setup: bool) -> void:
	var path: String = String(made["path"])
	var shelf_name: String = oid.left(7)
	for shelf: Dictionary in session.shelves():
		if String(shelf["oid"]) == oid:
			shelf_name = String(shelf["name"])
	var finish: Callable = func(ok: bool) -> void:
		if ok:
			made["restored"] = shelf_name
		_show_created(made)
		if setup:
			run_setup(path)
	var job: int = session.restore_shelf_in_new_worktree(path, oid)
	if job < 0:
		finish.call(false)
		return
	_track(job, tr("Restoring “%s” in %s") % [shelf_name, path.get_file()], "", finish)


## Runs the repository's setup in new worktree `path`.
func run_setup(path: String) -> void:
	var job: int = session.run_worktree_setup(path)
	if job >= 0:
		_setups[job] = path
		_track(job, tr("Setting up %s") % path.get_file())


## The success toast of a create: the folder, what the branch is based on
## when the fetch fell back (`made`: `created_worktree`), and Undo.
func _show_created(made: Dictionary) -> void:
	if feedback == null or feedback.toasts == null:
		return
	var path: String = String(made["path"])
	var text: String = tr("New worktree %s") % path.get_file()
	if made.has("restored"):
		text += "  ·  " + tr("restored “%s”") % String(made["restored"])
	var stale: Dictionary = made.get("stale", {})
	if not stale.is_empty():
		var fetched: int = int(stale["fetched_at"])
		text += "  ·  " + (tr("based on %s from %s") % [String(stale["base"]),
				ago(int(Time.get_unix_time_from_system()) - fetched)] if fetched > 0
				else tr("based on the last fetched %s") % String(stale["base"]))
	feedback.toasts.show_success(text, func() -> void: undo_new_worktree(path))


## Undoes the create of new worktree `path` (see
## `RepoSession.undo_new_worktree`): its view closes first, and shows again
## when the undo is refused.
func undo_new_worktree(path: String) -> void:
	if session.can_undo_new_worktree(path):
		when_clear("worktrees", PackedStringArray([path]), _undo_new_worktree.bind(path))


func _undo_new_worktree(path: String) -> void:
	close_requested.emit(path)
	var job: int = session.undo_new_worktree(path)
	_track(job, tr("Removing the new worktree %s") % path.get_file(), "", func(ok: bool) -> void:
		if not ok:
			open_requested.emit(path))


## A failed setup: a toast with the command's output (Details), Run again
## and Open terminal. The worktree stays. On an SSH host whose connection
## dropped, the host stops the command.
func _on_setup_failed(path: String, error: Dictionary) -> void:
	if feedback == null or feedback.toasts == null:
		return
	var code: int = int(error.get("exit_code", -1))
	var message: String = tr("The command exited with code %d.") % code if code >= 0 \
			else String(error.get("stderr", "")).strip_edges().get_slice("\n", 0)
	if String(error.get("kind", "")) == "ssh_connect":
		message = tr("Disconnected from %s") % String(Core.ssh_location(path).get("name", ""))
	var fixes: Array[Dictionary] = [
		{"label": "Run again", "run": func() -> void: run_setup(path)},
		{"label": "Open terminal", "run": func() -> void: open_terminal(path)},
	]
	feedback.toasts.show_toast(tr("Setup failed in %s") % path.get_file(), message,
			"%s\n\n%s" % [String(error.get("command", "")), String(error.get("stderr", ""))], fixes)


## Edits what this repository's new worktrees get: files to copy from the
## main worktree (patterns, one per line) and a command to run there.
func edit_worktree_setup() -> void:
	var setup: Dictionary = session.worktree_setup()
	_begin_form("worktree_setup", "Worktree setup", "Save", func(values: Dictionary) -> void:
		session.set_worktree_setup(String(values["copy"]).split("\n", false), String(values["command"])))
	_form.add_note("New worktrees get these from the main worktree. Kept in gitbello, not in the repository.")
	_form.add_text("copy", "Copy files", "\n".join(setup.get("copy", PackedStringArray())), ".env*\n.vscode/")
	_form.add_line("command", "Then run", String(setup.get("command", "")), false, "npm ci")
	_form.open()


## Where the folder field's relative paths start: the main worktree's root.
func _folder_base() -> String:
	for wt: Dictionary in session.worktrees():
		if bool(wt["is_main"]):
			return String(wt["path"])
	return session.main_worktree() if not session.main_worktree().is_empty() else session.toplevel()


## `path` as the folder field shows it: relative when inside `_folder_base()`.
func _shown_folder(path: String) -> String:
	var inside: String = Paths.relative(path, _folder_base())
	return inside if not inside.is_empty() else path


## The folder field's `text` as a full path (on an SSH host, a path there as
## its URL).
func _folder_path(text: String) -> String:
	if session.is_ssh() and text.begins_with("/"):
		var base: String = _folder_base()
		return base.substr(0, base.find("/", "ssh://".length())) + text
	return text if text.is_empty() or text.is_absolute_path() else _folder_base().path_join(text)


## The typed branch name, or "" while it is just the branch prefix.
func _typed_name(values: Dictionary) -> String:
	var typed: String = String(values["name"])
	return "" if typed == String(Core.settings()["branch_prefix"]) else typed


## A picked empty folder is the worktree's folder; any other is where it
## goes, in a folder named after the branch.
func _pick_task_folder(dir: String) -> String:
	if Core.new_worktree_path_error(dir).is_empty():
		_folder_edited = true
		_after_folder_pick.call_deferred()
		return _shown_folder(dir)
	_folder_edited = false
	_folder_parent = dir
	_after_folder_pick.call_deferred()
	return _shown_folder(_task_folder(_worktree_branch()))


## A picked folder: the field shows while it is the worktree's own folder.
func _after_folder_pick() -> void:
	_form.set_field_visible("folder", _folder_edited)
	_show_task_folder()
	_form.revalidate()


## The new-task folder for branch `name` (just the picked folder, or "",
## without a name).
func _task_folder(branch: String) -> String:
	if branch.is_empty():
		return _folder_parent.path_join("") if not _folder_parent.is_empty() else ""
	var path: String = session.worktree_path_for(branch)
	return _folder_parent.path_join(path.get_file()) if not _folder_parent.is_empty() else path


func _on_form_field(key: String) -> void:
	if _form_kind == "delete_worktree":
		if key == "delete_branch":
			_form.set_field_visible("remote", bool(_form.values()["delete_branch"]))
		return
	if _form_kind != "task" and _form_kind != "move_worktree":
		return
	if key == "folder":
		_folder_edited = true
		_show_task_folder()
	elif key == "name":
		_branch_list.show_for(_typed_name(_form.values()))


func open_worktree(path: String) -> void:
	open_requested.emit(path)


func lock_worktree(path: String) -> void:
	_begin_form("lock", "Lock worktree", "Lock", func(values: Dictionary) -> void:
		_track(session.lock_worktree(path, String(values["reason"])), "Locking"))
	_form.add_note("A locked worktree is not offered as missing by Clean up, for example while its folder is on a removable disk.")
	_form.add_line("reason", "Reason", "", false, "Optional")
	_form.open()


func unlock_worktree(path: String) -> void:
	_track(session.unlock_worktree(path), "Unlocking")


## Asks where linked worktree `worktree` (a chip's ref: `path`, `short`,
## `branch`, `detached`) goes: New worktree's folder row, named after its
## branch. When its folder already has that name, or it is detached, the row
## starts as the field on its current folder and Move waits for a change.
func move_worktree(worktree: Dictionary) -> void:
	when_clear("worktrees", PackedStringArray([String(worktree["path"])]), _ask_move.bind(worktree))


func _ask_move(worktree: Dictionary) -> void:
	_move_from = String(worktree["path"])
	_move_branch = "" if bool(worktree.get("detached", false)) else String(worktree.get("branch", ""))
	_folder_edited = false
	_folder_parent = ""
	_begin_form("move_worktree", tr("Move worktree %s") % String(worktree.get("short", _folder_name(_move_from))),
			"Move", func(_values: Dictionary) -> void: move_requested.emit(_move_from, _asked_folder(), false))
	_form.add_folder("folder", "Folder", "", "", _pick_task_folder)
	_form.set_browsable("folder", not session.is_ssh())
	_form.set_field_visible("folder", false)
	_form.add_control("folder_preview", "Folder", _folder_preview())
	var named: String = _task_folder(_move_branch) if not _move_branch.is_empty() else ""
	if named.is_empty() or Paths.same(named, _move_from):
		_folder_edited = true
		(_form.field("folder") as LineEdit).text = _shown_folder(_move_from)
		_form.set_field_visible("folder", true)
	_show_task_folder()
	_form.validator = _check_move
	_form.open()
	if _folder_edited:
		var line: LineEdit = _form.field("folder") as LineEdit
		line.grab_focus()
		line.caret_column = line.text.length()


func _check_move(_values: Dictionary) -> String:
	var asked: String = _asked_folder()
	if asked.is_empty():
		return tr("Choose a folder")
	if Paths.same(asked, _move_from):
		return tr("Already here")
	return ""


## Moves worktree `pending.from` to `pending.to` (or, with `pending.undo`,
## takes back the repository's newest move), from this worktree; `then`
## gets `{from, to}` of where it went, or {} when it failed. A move shows a
## toast with Undo.
func run_worktree_move(pending: Dictionary, then: Callable) -> int:
	var from: String = String(pending["from"])
	var to: String = String(pending["to"])
	_worktree_moves[from.replace("\\", "/")] = pending
	var undo: bool = bool(pending["undo"])
	var job: int = session.undo_worktree_move() if undo else session.move_worktree(from, to)
	var shown_to: String = to if undo else Core.free_worktree_path(to)
	var done: String = "" if undo else tr("Moved %s → %s") % [_folder_name(from), _folder_name(shown_to)]
	var doing: String = tr("Moving %s back") % _folder_name(from) if undo else tr("Moving %s") % _folder_name(from)
	return _track(job, doing, done, func(ok: bool) -> void:
			then.call(session.moved_worktree(job) if ok else {}),
			null, Callable() if undo else undo_worktree_move)


## Takes back the repository's newest worktree move (Edit → Undo, the
## toast's Undo).
func undo_worktree_move() -> void:
	var newest: Dictionary = session.newest_worktree_move()
	if not newest.is_empty():
		when_clear("undo_move", PackedStringArray(), func() -> void:
			move_requested.emit(String(newest["to"]), String(newest["from"]), true))


## Moves again the worktree whose move failed with `error` (a program was
## running from its folder), to the same folder.
func retry_worktree_move(error: Dictionary) -> void:
	var pending: Dictionary = _worktree_moves.get(moved_worktree(error), {})
	if not pending.is_empty():
		when_clear("worktrees", PackedStringArray([String(pending["from"])]), func() -> void:
			move_requested.emit(String(pending["from"]), String(pending["to"]), bool(pending["undo"])))


## The worktree a failed move was moving (`worktree move <path>`), or "".
static func moved_worktree(error: Dictionary) -> String:
	var command: String = String(error.get("command", ""))
	return command.trim_prefix("worktree move ") if command.begins_with("worktree move ") else ""


## Locate…: asks where missing worktree `worktree` (a chip's ref) went, in
## the native folder dialog opened at its old folder's parent.
func locate_worktree(worktree: Dictionary) -> void:
	var old: String = String(worktree["path"])
	var dialog: FileDialog = FileDialog.new()
	dialog.use_native_dialog = true
	dialog.access = FileDialog.ACCESS_FILESYSTEM
	dialog.file_mode = FileDialog.FILE_MODE_OPEN_DIR
	dialog.title = tr("Locate %s") % _folder_name(old)
	var parent: String = old.replace("\\", "/").trim_suffix("/").get_base_dir()
	if DirAccess.dir_exists_absolute(parent):
		dialog.current_dir = parent
	dialog.dir_selected.connect(func(picked: String) -> void: locate_worktree_at(old, picked))
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible:
			dialog.queue_free())
	add_child(dialog)
	dialog.popup_centered_ratio(0.6)


## Points missing worktree `old` at folder `picked` (refused with a reason
## when it is not that worktree); `worktree_located` follows.
func locate_worktree_at(old: String, picked: String) -> int:
	var job: int = session.locate_worktree(old, picked)
	return _track(job, tr("Locating %s") % _folder_name(old), tr("Found %s") % _folder_name(picked),
			func(ok: bool) -> void:
				var moved: Dictionary = session.moved_worktree(job) if ok else {}
				if not moved.is_empty():
					worktree_located.emit(String(moved["from"]), String(moved["to"])))


## Asks before deleting `worktree` (a chip's ref: `path`, `short`, `branch`,
## `detached`, `changed`, `locked`), offering to delete its branch too
## (ticked once the check finds it merged) and its remote branch. It opens
## at once and the checks fill in: whether the branch is merged and, for a
## detached worktree, the branch a rebase or bisect there started from, or
## the commits on no branch (the toast after the delete offers to keep them).
func remove_worktree(worktree: Dictionary) -> void:
	# One git lists no more is only kept for its unsaved edits: it goes with them.
	var ask: Callable = func() -> void: pass
	if not bool(worktree.get("unlisted", false)):
		ask = _ask_remove_worktree.bind(worktree)
	when_clear("worktrees", PackedStringArray([String(worktree["path"])]), ask)


func _ask_remove_worktree(worktree: Dictionary) -> void:
	var path: String = String(worktree["path"])
	var listed: Dictionary = _worktree_at(path)
	var branch: String = "" if bool(worktree.get("detached", false)) else String(worktree.get("branch", ""))
	# As listed now: the question before this form may have saved files.
	var changed: int = int(listed.get("changed", -1))
	_worktree_delete = {"path": path, "changed": changed if changed >= 0 else int(worktree.get("changed", 0)),
		"conflicts": int(listed.get("conflicts", 0)), "prunable": bool(worktree.get("prunable", false)),
		"missing": bool(worktree.get("prunable", false)),
		"locked": bool(worktree.get("locked", false)), "operation": String(listed.get("operation", "")),
		"head": String(listed.get("head", "")), "unreferenced": 0, "branch_info": {}, "rebasing": false}
	_begin_delete_form("delete_worktree", "Delete worktree", _worktree_delete, _submit_worktree_delete)
	_form.add_item("folder", &"Folder", String(worktree.get("short", _folder_name(path))), true, true,
			_folder_facts(), false, path)
	if not branch.is_empty():
		_add_branch_rows(_start_delete_info(branch, {"kind": "worktree"}))
	# A missing folder has nothing to check: no changes, operation or HEAD left.
	_worktree_info_job = session.load_worktree_delete_info(path) \
			if branch.is_empty() and not bool(_worktree_delete["missing"]) else -1
	_form.open()


## The branch rows of the worktree delete (`info`: delete info), unticked
## until the check finds it merged; the remote row shows with the branch's.
func _add_branch_rows(info: Dictionary) -> void:
	_worktree_delete["branch_info"] = info
	_form.add_item("delete_branch", &"GitBranch", String(info["branch"]), false, false,
			_worktree_branch_facts(info, _delete_info_pending()))
	var remote: String = String(info["remote"])
	if not remote.is_empty():
		_form.add_item("remote", &"GitRemote", remote, false, false, [], true)
		_form.set_field_visible("remote", false)


func _worktree_branch_facts(info: Dictionary, pending: bool) -> Array[Dictionary]:
	return _branch_facts(info, pending)


## The branch's check arrived: its facts, and ticks for a merged branch (a
## rebasing one stays as the user left it).
func _show_worktree_branch(info: Dictionary) -> void:
	_worktree_delete["branch_info"] = info
	_form.set_item_facts("delete_branch", _worktree_branch_facts(info, false))
	if not bool(_worktree_delete["rebasing"]):
		_form.suggest_item("delete_branch", _merged(info))
	_form.suggest_item("remote", _merged(info))
	_form.fit()


func _on_worktree_info(job: int) -> void:
	if job < 0 or job != _worktree_info_job or _form_kind != "delete_worktree" or not _form.visible:
		return
	_worktree_info_job = -1
	var info: Dictionary = session.worktree_delete_info()
	if info.is_empty() or not Paths.same(String(info["path"]), String(_worktree_delete["path"])):
		return
	_worktree_delete["operation"] = String(info["operation"])
	var branch: String = String(info["branch"])
	if not branch.is_empty():
		_worktree_delete["rebasing"] = String(info["operation"]) == "rebase"
		_add_branch_rows(_start_delete_info(branch, {"kind": "worktree"}))
	elif int(info["unreferenced"]) > 0 and String(info["operation"]).is_empty():
		_worktree_delete["unreferenced"] = int(info["unreferenced"])
		_worktree_delete["head"] = String(info["head"])
	_form.set_item_facts("folder", _folder_facts())
	_form.fit()


## What deleting the worktree loses: its changes and lock, the operation in
## progress there, and the commits on no branch.
func _folder_facts() -> Array[Dictionary]:
	if bool(_worktree_delete.get("missing", false)):
		return [_fact(tr("Folder already gone"), &"", tr("Only git's record of the worktree goes"), &"StatusWarning")]
	var out: Array[Dictionary] = _worktree_facts(_worktree_delete)
	var operation: String = String(_worktree_delete["operation"])
	if OPERATION_FACTS.has(operation):
		out.append(_fact(tr(OPERATION_FACTS[operation]), &"warning"))
	var lost: int = int(_worktree_delete["unreferenced"])
	if lost > 0:
		out.append(_fact(tr("1 commit on no branch") if lost == 1 else tr("%d commits on no branch") % lost,
				&"warning", tr("Commits that no branch or tag has go with the folder")))
	return out


## A free branch name for a detached worktree's commits: its folder's name.
func _keep_name(path: String) -> String:
	var base: String = _folder_name(path).strip_edges().replace(" ", "-")
	if not Core.ref_name_error(base).is_empty():
		base = "kept-commits"
	var free: String = base
	var n: int = 2
	while not _branch_ref("branch", free).is_empty():
		free = "%s-%d" % [base, n]
		n += 1
	return free


func _submit_worktree_delete(values: Dictionary, shelving: bool) -> void:
	var info: Dictionary = _worktree_delete["branch_info"]
	var branch: String = String(info.get("branch", "")) if bool(values.get("delete_branch", false)) else ""
	var remote: String = String(info.get("remote", "")) \
			if not branch.is_empty() and bool(values.get("remote", false)) else ""
	# Deleted before the check came back: there may be such commits.
	var loose: Dictionary = {}
	if (int(_worktree_delete["unreferenced"]) > 0 or _worktree_info_job >= 0) \
			and not String(_worktree_delete["head"]).is_empty():
		loose = {"count": int(_worktree_delete["unreferenced"]), "oid": String(_worktree_delete["head"])}
	# An operation in progress (a stopped rebase, say) goes with the folder.
	var force: bool = int(_worktree_delete["changed"]) > 0 or bool(_worktree_delete["locked"]) \
			or not String(_worktree_delete["operation"]).is_empty()
	delete_requested.emit(String(_worktree_delete["path"]), force, branch, remote, loose, shelving)


## Deletes worktree `path` from this worktree, with `branch` unless empty
## (merged or not: the dialog said what goes) and remote branch `remote`
## unless empty; deleting the branch offers Undo. `loose` (`{count, oid}`,
## unless empty) are a detached worktree's commits on no branch, which the
## toast offers to keep; `shelving` first puts its changes on a shelf.
func delete_worktree(path: String, force: bool, branch: String, remote: String = "",
		loose: Dictionary = {}, shelving: bool = false) -> void:
	_worktree_deletes[path.replace("\\", "/")] = {"force": force, "branch": branch, "remote": remote, "loose": loose,
		"shelve": shelving}
	var names: Array[Dictionary] = [{"icon": &"GitWorktree", "text": _folder_name(path)}]
	if not branch.is_empty():
		_run_branch_delete(branch, remote, path, force, shelving)
		return
	var message: String = ""
	var actions: Array[Dictionary] = []
	if not loose.is_empty():
		var count: int = int(loose["count"])
		if count > 0:
			message = tr("1 commit on no branch") if count == 1 else tr("%d commits on no branch") % count
		actions.append({"label": "Keep as branch", "run": _keep_as_branch.bind(path, String(loose["oid"]))})
	var job: int = session.remove_worktree(path, force, shelving)
	_track(job, "Deleting worktree", "", _show_shelved.bind(job, "Deleted worktree", names,
			PackedStringArray([path]), Callable(), message, actions), null, Callable(), "", names)


## Makes a branch at `oid`, the commit deleted worktree `path` had checked
## out, named after its folder.
func _keep_as_branch(path: String, oid: String) -> void:
	var branch: String = _keep_name(path)
	_track(session.create_branch(branch, oid, false), tr("Creating %s") % branch, tr("Created branch %s") % branch)


## Deletes again the worktree whose deletion failed with `error` (a program
## was using its folder), with the same choices. With unsaved edits typed
## there since, asks about them and opens Delete worktree again: what they
## leave was not in those choices.
func retry_worktree_delete(error: Dictionary) -> void:
	var path: String = removed_worktree(error)
	if not session.unsaved_in_reach("worktrees", PackedStringArray([path])).is_empty():
		var listed: Dictionary = _worktree_at(path)
		remove_worktree(RepoTab.worktree_ref(listed) if not listed.is_empty() else {"path": path, "unlisted": true})
		return
	var choice: Dictionary = _worktree_deletes.get(path, {})
	delete_worktree(path, bool(choice.get("force", false)), String(choice.get("branch", "")),
			String(choice.get("remote", "")), choice.get("loose", {}) as Dictionary, bool(choice.get("shelve", false)))


## The worktree a failed `git worktree remove` was deleting, or "".
static func removed_worktree(error: Dictionary) -> String:
	var command: String = String(error.get("command", ""))
	if not command.begins_with("worktree remove "):
		return ""
	return command.trim_prefix("worktree remove ").trim_prefix("-f -f ")


# --- Clean up -------------------------------------------------------------------

## Deletes what the Clean up window has selected (`CleanupParts.picked`), in
## one step with one Undo (the folders do not come back). It asks first about
## unsaved edits in the folders, then about their local changes, those just
## saved among them: shelve them or discard them, for all of them. `started`
## runs once it is under way (the window closes).
func clean_up(pick: Dictionary, started: Callable = Callable()) -> void:
	var folders: PackedStringArray = PackedStringArray(pick["folders"])
	var typed: PackedStringArray = PackedStringArray()
	for path: String in folders:
		if not session.unsaved_in_reach("worktrees", PackedStringArray([path])).is_empty():
			typed.append(path)
	when_clear("worktrees", folders, _ask_clean_up.bind(pick, typed, started))


func _ask_clean_up(pick: Dictionary, typed: PackedStringArray, started: Callable) -> void:
	var changed: Array[Dictionary] = _changed_now(pick, typed)
	pick["changed"] = changed
	if changed.is_empty():
		_run_clean_up(pick, false, started)
		return
	var question: FormDialog = _question("Local changes", "Shelve and delete", &"GitShelf",
			_run_clean_up.bind(pick, true, started))
	var items: Array[Dictionary] = []
	var stays: bool = false
	for folder: Dictionary in changed:
		var facts: Array[Dictionary] = []
		if int(folder["conflicts"]) > 0:
			stays = true
			facts.append(_fact(tr("conflicts"), &"error", tr("Conflicts: can't be shelved")))
		var count: int = int(folder["changed"])
		facts.append(_fact(tr("1 changed file") if count == 1 else tr("%d changed files") % count, &"warning"))
		items.append({"icon": &"GitWorktree", "text": _folder_name(String(folder["path"])), "facts": facts,
				"tooltip": String(folder["path"]), "plain": true})
	question.add_items(items)
	if stays:
		question.add_note("Changes with conflicts can't be shelved: Shelve and delete keeps that worktree.")
	question.set_alternative("Discard and delete", _run_clean_up.bind(pick, false, started), true)
	question.open()


## The picked folders with changes, `{path, changed, conflicts}` each: as
## Clean up's look found them or, when that is more, as they are listed now;
## those in `typed` (a save or discard of unsaved edits came since) as listed.
func _changed_now(pick: Dictionary, typed: PackedStringArray) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	var seen: Dictionary[String, Dictionary] = {}
	for folder: Dictionary in pick["changed"]:
		seen[String(folder["path"])] = folder
	for path: String in PackedStringArray(pick["folders"]):
		var folder: Dictionary = seen.get(path, {"changed": 0, "conflicts": 0})
		var listed: Dictionary = _worktree_at(path)
		var count: int = int(listed.get("changed", -1))
		if count > int(folder["changed"]) or (count >= 0 and typed.has(path)):
			folder = listed
		if int(folder["changed"]) > 0:
			out.append({"path": path, "changed": int(folder["changed"]), "conflicts": int(folder.get("conflicts", 0))})
	return out


func _run_clean_up(pick: Dictionary, keep: bool, started: Callable) -> void:
	var changed: PackedStringArray = PackedStringArray()
	var shelved: PackedStringArray = PackedStringArray()
	# Shelving can't take conflicts: core leaves these where they are.
	var kept: PackedStringArray = PackedStringArray()
	for folder: Dictionary in pick["changed"]:
		changed.append(String(folder["path"]))
		if keep:
			(kept if int(folder["conflicts"]) > 0 else shelved).append(String(folder["path"]))
	var folders: PackedStringArray = PackedStringArray(pick["folders"])
	for path: String in folders:
		if kept.has(path):
			continue
		close_requested.emit(path)
		# What Try again repeats when git could not delete the folder.
		_worktree_deletes[path.replace("\\", "/")] = {"force": changed.has(path), "branch": "",
				"shelve": shelved.has(path)}
	var job: int = session.clean_up(folders, changed, PackedStringArray(pick["branches"]),
			PackedStringArray(pick["remotes"]), PackedStringArray(pick["shelves"]), keep)
	_track(job, "Cleaning up", "", _show_cleaned.bind(job, folders))
	if job >= 0 and started.is_valid():
		started.call()


## The toast of clean up `job`: what went, by kind, what stayed (with why in
## Details), the shelves made of local changes in `worktrees`, and Undo.
func _show_cleaned(ok: bool, job: int, worktrees: PackedStringArray) -> void:
	if not ok:
		return
	var done: Dictionary = session.cleaned_up(job)
	for path: String in PackedStringArray(done["folders"]):
		Core.forget_commit_groups(path)
	var names: Array[Dictionary] = []
	for entry: Array in [["branches", &"GitBranch", "%d branches"], ["folders", &"GitWorktree", "%d worktrees"],
			["remotes", &"GitRemote", "%d remote branches"]]:
		var list: PackedStringArray = PackedStringArray(done[entry[0]])
		if list.size() == 1:
			names.append({"icon": entry[1], "text": _folder_name(list[0]) if entry[0] == "folders" else list[0]})
		elif not list.is_empty():
			names.append({"icon": entry[1], "text": tr(String(entry[2])) % list.size()})
	var shelves: int = int(done["shelves"])
	if shelves > 0:
		names.append({"icon": &"GitShelf", "text": tr("1 shelf") if shelves == 1 else tr("%d shelves") % shelves})
	var undoable: bool = shelves > 0 or not PackedStringArray(done["branches"]).is_empty() \
			or not PackedStringArray(done["remotes"]).is_empty()
	_show_cleaned_up(job, tr("Cleaned up"), names, worktrees, undo_clean_up if undoable else Callable(), done["failed"])


## The toast `text` of a job that deleted `names`, with the shelves it made
## of changes in `worktrees`, what `failed` to go (why in Details) and `undo`.
func _show_cleaned_up(job: int, text: String, names: Array[Dictionary], worktrees: PackedStringArray, undo: Callable,
		not_deleted: Array) -> void:
	var kept: PackedStringArray = PackedStringArray()
	var reasons: PackedStringArray = PackedStringArray()
	for failed: Dictionary in not_deleted:
		kept.append(String(failed["name"]))
		reasons.append("%s\n%s" % [failed["name"], String(failed["error"]["stderr"]).strip_edges()])
	var more: Array[Dictionary] = []
	if not kept.is_empty():
		more.append({"label": "Details", "run": func() -> void:
			feedback.toasts.show_details(tr("Not deleted"), "\n\n".join(reasons))})
	_show_shelved(true, job, text, names, worktrees, undo,
			tr("Kept: %s") % ", ".join(kept) if not kept.is_empty() else "", more)


## Takes back the newest clean up, but for its folders.
func undo_clean_up() -> void:
	_track(session.undo_cleanup(), "Restoring", "Restored")


# --- Follow-ups ---------------------------------------------------------------

func _on_job_finished(job: int, _label: String, ok: bool, error: Dictionary) -> void:
	var kind: String = String(error.get("kind", ""))
	if _checkouts.has(job):
		var entry: Dictionary = _checkouts[job]
		_checkouts.erase(job)
		# Changes that appeared after the switch started: ask now.
		if not ok and kind == "local_changes" \
				and session.edits_hidden_in(String(error.get("stderr", ""))).is_empty():
			ask_switch(String(entry["name"]), entry["start"], entry.get("origin") as Control,
					entry.get("then", Callable()))
	elif _tag_pushes.has(job):
		var tag: String = _tag_pushes[job]
		_tag_pushes.erase(job)
		if ok:
			push_tag(tag)
	elif _tasks.has(job):
		var task: Dictionary = _tasks[job]
		_tasks.erase(job)
		var made: Dictionary = session.created_worktree(job) if ok else {}
		if not made.is_empty():
			open_requested.emit(String(made["path"]))
			if not String(task["restore"]).is_empty():
				_restore_in_created(made, String(task["restore"]), bool(task["setup"]))
				return
			_show_created(made)
			if bool(task["setup"]):
				run_setup(String(made["path"]))
	elif _setups.has(job):
		var setup_path: String = _setups[job]
		_setups.erase(job)
		if not ok and kind != "cancelled":
			_on_setup_failed(setup_path, error)
	elif _merges.has(job):
		var merge: Dictionary = _merges[job]
		_merges.erase(job)
		if ok and String(merge["mode"]) == "pick":
			if bool(merge["no_commit"]):
				var picked: PackedStringArray = merge["message"]
				message_suggested.emit(picked[0], picked[1])
				changes_requested.emit(false)
		elif ok and String(merge["mode"]) == "squash":
			suggest_squash(merge["commits"], String(merge["shown"]), _here())
		elif not ok and kind == "conflict":
			# The banner says what is left to resolve.
			changes_requested.emit(true)
	elif _rewrites.has(job):
		_rewrites.erase(job)
		if not ok and kind == "conflict":
			changes_requested.emit(true)


## Runs `run` now when no unsaved edits are in the way of an operation
## reaching `reach` (`RepoSession.unsaved_in_reach`, with `names`) and returns
## the job it returns, if any; else -1: it runs once the question about them
## is answered (Cancel runs `cancelled`). Operations with a dialog of their
## own ask before it opens.
func when_clear(reach: String, names: PackedStringArray, run: Callable, cancelled: Callable = Callable()) -> int:
	var job: Array[int] = [-1]
	var go: Callable = func() -> void:
		# `run` may wait for a question of its own: no job to return then.
		var started: Variant = await run.call()
		if started is int:
			job[0] = int(started)
	if unsaved != null:
		unsaved.clear(reach, names, go, cancelled)
	else:
		go.call()
	return job[0]


## `when_clear` for an operation that can write any file of this worktree.
func _when_worktree_clear(run: Callable) -> int:
	return when_clear("worktree", PackedStringArray(), run)


## Reports `job` to `feedback` (see `Feedback.track`) and returns it.
func _track(job: int, doing: String, done: String = "", then: Callable = Callable(),
		origin: Control = null, undo: Callable = Callable(), short: String = "",
		names: Array[Dictionary] = []) -> int:
	if feedback != null:
		feedback.track(session, job, doing, done, origin, then, undo, short, names)
	elif then.is_valid():
		then.call(job >= 0)
	return job


func _begin_form(kind: String, title_text: String, ok_text: String, on_submit: Callable) -> void:
	_form_kind = kind
	_form.begin(title_text, ok_text, on_submit)


## Starts a yes/no question titled `title_text` whose OK (`ok_text`, with
## `icon`) runs `run`; `danger` makes OK red (deletes, discards, a force
## push). Name what it acts on with `add_subject` (and at most one
## `add_note`), then `open()` it.
func _question(title_text: String, ok_text: String, icon: StringName, run: Callable,
		danger: bool = false) -> FormDialog:
	_confirm.begin(title_text, ok_text, func(_values: Dictionary) -> void: run.call())
	_confirm.narrow()
	if not icon.is_empty():
		_confirm.set_ok_icon(AppTheme.icon(icon))
	if danger:
		_confirm.make_destructive()
	return _confirm


## Bringing commits into Changes over local edits to `overlap`: Shelve and
## continue runs `run`.
func ask_shelve_first(overlap: PackedStringArray, run: Callable) -> void:
	var question: FormDialog = _question("Bring into Changes", "Shelve and continue", &"GitShelf", run)
	var shelved: Array = [{"text": tr("Shelved first")}]
	if overlap.size() == 1:
		question.add_subject(&"FileModified", overlap[0].get_file(), shelved, "", "", overlap[0], "M")
	else:
		question.add_subject(&"FileList", _files(overlap.size()), shelved)
	question.add_note("Your edits to these files wait on a shelf until you restore it from Changes.")
	question.open()


## A commit as a question's chip names it: its subject, shortened (the chip
## sets it apart, so no quotes), or its short hash.
static func commit_name(oid: String, subject: String) -> String:
	return ShortHash.subject(subject, oid, 48).trim_prefix("“").trim_suffix("”")


# --- Stacks -------------------------------------------------------------------

## Why Restack can't run on `branch`'s stack (translated), or "": a Restack
## paused somewhere, the stack up to date, or a worktree holding one of its
## branches with local changes or an operation in progress. Other worktrees
## (the base's, unrelated branches') don't count.
func restack_block(branch: String) -> String:
	var info: Dictionary = session.stack_info(branch)
	if info.is_empty():
		return tr("Not in a stack")
	var paused: Dictionary = session.restack_paused()
	if not paused.is_empty():
		return tr("Restack paused at %s") % String(paused["branch"])
	if bool(info["up_to_date"]):
		return tr("Stack is up to date")
	var held: PackedStringArray = info["worktrees"]
	for worktree: Dictionary in session.worktrees():
		var path: String = String(worktree["path"])
		if not held.has(path) and not Array(held).any(func(p: String) -> bool: return Paths.same(p, path)):
			continue
		var where: String = String(worktree["short_name"])
		var operation: String = String(worktree["operation"])
		if not operation.is_empty():
			return tr("%s: %s") % [where, tr(String(OPERATION_FACTS.get(operation, operation)))]
		if int(worktree["tracked_changed"]) > 0:
			return tr("%s has local changes") % where
	return ""


## Restack… for `branch`'s stack: the check dialog first, then the Restack.
func restack(branch: String) -> void:
	when_clear("stack", PackedStringArray([branch]), _stack.restack.bind(branch))


## Restack's and Push stack's flows (for tests and screenshots).
func stack_flows() -> StackFlows:
	return _stack


## Puts back what Restack job `job` moved, all or nothing (the stack bar's
## undo strip).
func undo_restack(job: int) -> void:
	var count: int = (session.restacked(job).get("moves", []) as Array).size()
	var names: String = tr("1 branch") if count == 1 else tr("%d branches") % count
	when_clear("undo_restack", PackedStringArray([str(job)]), func() -> void:
		_track(session.undo_restack(job), tr("Putting back %s") % names, tr("Put back %s") % names))


## Deletes `branch`, which a Restack took out of its stack as merged, with
## the existing flows: the Delete worktree form when a linked worktree has
## it checked out (its branch row ticked once found merged; deleting the
## worktree shown here shows another first), else the branch delete (the
## main worktree is never deleted: on its branch, the delete switches first).
func delete_merged(branch: String) -> void:
	for wt: Dictionary in session.worktrees():
		if String(wt["branch"]) == branch and not bool(wt["detached"]) and not bool(wt["is_main"]):
			remove_worktree(RepoTab.worktree_ref(wt))
			return
	delete_branch(branch)


## Shows worktree `path` on its resolver (a Restack stopped there).
func show_conflicts_in(path: String) -> void:
	conflicts_requested.emit(path)


## Stacks `branch` on `parent` (Stack on…'s choice).
func stack_on(branch: String, parent: String) -> int:
	return _track(session.set_stack_parent(branch, parent), tr("Stacking %s on %s") % [branch, parent])


func remove_from_stack(branch: String) -> int:
	return _track(session.remove_from_stack(branch), tr("Removing %s from its stack") % branch)


## Push stack: plans what each branch of `branch`'s stack needs, then pushes,
## confirming first when a force push is among them.
func push_stack(branch: String) -> void:
	_stack.push_stack(branch)
