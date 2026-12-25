class_name CommitBox
extends VBoxContainer
## Commit message (summary and body), temporary amend mode and the commit button,
## which says what it commits ("Commit 2 files to main") and, when it cannot,
## why in its tooltip. Hook or git output from a failed commit is shown below
## until the next attempt. While a merge or cherry-pick is committed, the box
## starts with git's message, amend mode is unavailable, the button says what it
## finishes and, while it cannot, why under it ("Resolve login.rs first").
## Under the button, the undo strip offers the last unpushed commit (UX.md).
## Past 50 characters the summary shows its length at its right edge, in the
## warning colour past 72; it never blocks committing. At the summary's left
## edge, before a divider, an avatar button shows who commits (its card: name,
## email, the commit profile in effect and how it applies, or where it is
## set) and opens Commit as…; without a name and email it shows a warning and
## the commit button reads "Set name and email…" and opens Commit as…
## instead of committing.
## When a pre-commit or commit-msg hook rejects the commit, Commit anyway
## under its output commits again without hooks; when signing fails, Commit
## unsigned commits this once without signing. An empty box starts with
## `commit.template` (an untouched template counts as empty), and the unsent
## message is kept per worktree across restarts (`Core.commit_draft`).
## With commit groups (two or more chips), the box holds the selected
## group's message (typing goes into the group, picking another chip swaps
## it; greyed and empty while Ungrouped is picked), the button commits the
## groups as one run ("Commit 3 groups to main"), its ▾ adds Commit this
## group only, a run stopped by a hook shows that group's output with Commit
## anyway, and the undo strip takes back the whole run ("Committed 3
## groups", "Committed 1 of 3 groups").
## The ▾ stays clickable while the button is greyed: its menu also holds
## Commit empty (nothing ticked), Amend… (the last commit, as from History)
## and Sign off, a check item kept per repository; while it is on, the
## button's tooltip says "Signed off".

## A commit or amend finished successfully.
signal committed()
## A commit started by Commit and push succeeded: push the branch now.
signal push_requested()
## The selected commit group's message was typed (its chip shows it).
signal group_message_changed()

## The undo strip after a history edit made here (`%s`: the commit's subject).
const REWRITE_DONE: Dictionary[String, String] = {
	"reword": "Reworded “%s”", "squash": "Squashed “%s”",
	"move_up": "Moved “%s” up", "move_down": "Moved “%s” down", "drop": "Dropped “%s”",
	"fold_in": "Folded changes into “%s”", "move": "Moved “%s”", "squash_into": "Squashed into “%s”",
}
const THEME_TYPE: StringName = &"CommitBox"
const COMMIT_LABEL: String = "commit"
## Why Commit cannot run without a name and email (`commit_block_reason`).
const IDENTITY_MISSING: String = "Set your name and email"
const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")
## How a commit profile applies, by `commit_profile()["how"]` (a folder's
## text takes the folder).
const PROFILE_HOW: Dictionary[String, String] = {
	"repository": "%s · This repository", "folder": "%s · Folder %s", "global": "%s · Global setting",
}
## Where an identity is set, by `commit_identity()["source"]`.
const IDENTITY_SOURCES: Dictionary[String, String] = {
	"repository": "This repository", "global": "Global setting", "system": "System setting",
	"environment": "Environment",
}
## Summaries longer than this show their character count.
const SUMMARY_COUNT_FROM: int = 50
## Summaries longer than this show it in the warning colour.
const SUMMARY_LONG_FROM: int = 72
## The unsent message is saved this long after the last keystroke.
const DRAFT_SAVE_DELAY: float = 1.0

var session: RepoSession = null:
	set = set_session
## Shows the commit's progress on the button and its success; may be null.
var feedback: Feedback = null
## Asks to save the file typed in the diff before committing it.
var unsaved: UnsavedEdits = null

var _job: int = -1
var _message_job: int = -1
var _amending: bool = false
var _amend_head: String = ""
var _amend_subject: String = ""
var _draft_summary: String = ""
var _draft_body: String = ""
## The operation whose message filled the box (`kind:oid`), so it fills once.
var _filled_for: String = ""
## The message that fill put in the box, `[summary, body]`, so it can go
## when the operation ends (unless the user changed it).
var _filled_message: PackedStringArray = PackedStringArray(["", ""])
var _reason: Label = Label.new()
var _amend_hint: Label = Label.new()
var _amend_warning: Label = Label.new()
var _amend_confirm: FormDialog = FORM.instantiate() as FormDialog
var _confirm_origin: Control = null
var _undo_strip: HBoxContainer = HBoxContainer.new()
var _undo_icon: TextureRect = TextureRect.new()
var _undo_label: Label = Label.new()
var _undo_button: Button = Button.new()
## After a rebase or history edit: the branch before and after, in Compare.
var _compare_button: Button = Button.new()
## After a merge into the default branch: deletes the branch it brought in.
var _delete_button: Button = Button.new()
var _summary_count: Label = Label.new()
var _commit_anyway: Button = Button.new()
## After a signing failure: commits once more without signing.
var _commit_unsigned: Button = Button.new()
## Whether the last commit skipped hooks (Commit unsigned keeps that).
var _skipped_hooks: bool = false
## The commit message template, `[summary, body]` (both empty: none).
var _template: PackedStringArray = PackedStringArray(["", ""])
## The worktree whose draft the box holds (`RepoSession.repo_path()`).
var _draft_key: String = ""
var _draft_timer: Timer = Timer.new()
## Who commits, inside the summary's left edge: an avatar button, a divider.
var _identity_lead: HBoxContainer = HBoxContainer.new()
var _identity_button: Button = Button.new()
var _identity_avatar: AvatarView = AvatarView.new()
var _identity_picker: IdentityPicker = IdentityPicker.new()
## The running Commit as… job, or -1.
var _identity_job: int = -1
## Whether the running (or last failed) commit pushes once it succeeds: set
## by `commit`, so Commit anyway after a hook's rejection keeps it.
var _push_after: bool = false
## The ▾ joined to the commit button, and its menu (Commit and push).
var _more_button: Button = null
var _more_menu: ActionMenu = null
## The Ungrouped chip is picked: the box is greyed and empty.
var ungrouped: bool = false:
	set(value):
		ungrouped = value
		update_state()
## The selected commit group while the chips show, else -1.
var _group_id: int = -1
## The group whose message is in the box (-2: emptied for Ungrouped).
var _box_holds: int = -1
## Putting a group's message in the box (not typing).
var _loading_message: bool = false
## After a run stopped: 1 until the status refresh after it starts, 2
## until it ends (continuing sooner would fail: HEAD moved).
var _run_wait: int = 0
## Whether the message fields are greyed (`_set_greyed`).
var _greyed: bool = false
## The group Commit this group only commits (Commit anyway keeps it), or -1.
var _only_group: int = -1
## The running (or last failed) commit is an empty one (Commit empty):
## Commit anyway and Commit unsigned keep it so.
var _empty: bool = false

@onready var _summary: LineEdit = %Summary
@onready var _body: TextEdit = %Body
@onready var _amend_header: HBoxContainer = %AmendHeader
@onready var _amend_title: Label = %AmendTitle
@onready var _cancel_amend: Button = %CancelAmend
@onready var _commit_button: Button = %CommitButton
@onready var _output: TextEdit = %Output


func _ready() -> void:
	_build_identity_lead()
	_summary_count.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_summary_count.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_summary_count.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_summary_count.set_anchors_preset(Control.PRESET_RIGHT_WIDE)
	_summary_count.hide()
	_summary.add_child(_summary_count)
	_apply_theme()
	_commit_button.icon = Actions.icon(&"changes.commit")
	_summary.text_changed.connect(func(_t: String) -> void:
		_on_message_typed()
		update_state()
		_draft_timer.start())
	_summary.text_submitted.connect(func(_t: String) -> void: _body.grab_focus())
	_body.text_changed.connect(func() -> void:
		_on_message_typed()
		update_state()
		_draft_timer.start())
	_draft_timer.one_shot = true
	_draft_timer.wait_time = DRAFT_SAVE_DELAY
	_draft_timer.timeout.connect(save_draft)
	add_child(_draft_timer)
	_commit_anyway.text = tr("Commit anyway")
	_commit_anyway.tooltip_text = tr("Skips pre-commit and commit-msg hooks")
	_commit_anyway.size_flags_horizontal = Control.SIZE_SHRINK_END
	_commit_anyway.pressed.connect(func() -> void: commit_anyway(_commit_anyway))
	_commit_anyway.hide()
	_commit_unsigned.hide()
	_output.add_sibling(_commit_anyway)
	_commit_unsigned.name = "CommitUnsigned"
	_commit_unsigned.text = tr("Commit unsigned")
	_commit_unsigned.tooltip_text = tr("Commits this once without signing")
	_commit_unsigned.size_flags_horizontal = Control.SIZE_SHRINK_END
	_commit_unsigned.pressed.connect(func() -> void: commit_unsigned(_commit_unsigned))
	_commit_unsigned.hide()
	_commit_anyway.add_sibling(_commit_unsigned)
	_cancel_amend.pressed.connect(func() -> void: Actions.run_action(&"changes.cancel_amend", _cancel_amend))
	_commit_button.pressed.connect(func() -> void: commit())
	_commit_button.resized.connect(func() -> void:
		# Not while the button is "Set name and email…".
		if _job < 0 and not needs_identity():
			_commit_button.text = _fitted_button_text())
	_amend_hint.theme_type_variation = &"DimLabel"
	_amend_hint.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_amend_header.add_sibling(_amend_hint)
	_amend_warning.theme_type_variation = &"ErrorLabel"
	_amend_warning.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_amend_hint.add_sibling(_amend_warning)
	add_child(_amend_confirm)
	_undo_icon.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	_undo_icon.modulate.a = 0.6
	_undo_label.theme_type_variation = &"DimLabel"
	_undo_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_undo_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_undo_label.clip_text = true
	_undo_label.mouse_filter = Control.MOUSE_FILTER_PASS
	_undo_button.text = tr("Undo")
	_undo_button.icon = AppTheme.icon(&"Undo")
	_undo_button.pressed.connect(func() -> void: Actions.run_action(&"commit.undo", _undo_button))
	_undo_strip.add_child(_undo_icon)
	_compare_button.text = tr("Compare")
	_compare_button.pressed.connect(func() -> void:
		Actions.run_action(&"commit.compare_versions", _compare_button))
	_delete_button.icon = Actions.icon(&"branch.delete_merged")
	_delete_button.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_delete_button.pressed.connect(func() -> void:
		Actions.run_action(&"branch.delete_merged", _delete_button))
	_undo_strip.add_child(_undo_label)
	_undo_strip.add_child(_compare_button)
	_undo_strip.add_child(_delete_button)
	_undo_strip.add_child(_undo_button)
	_commit_button.add_sibling(_undo_strip)
	_reason.theme_type_variation = &"DimLabel"
	_reason.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_reason.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_reason.clip_text = true
	_reason.hide()
	_commit_button.add_sibling(_reason)
	# Once the reason and the undo strip took their places under the button.
	_build_more_button()
	_undo_strip.hide()
	if session != null:
		_restore_draft()
	update_state()


func _notification(what: int) -> void:
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
		_fit_delete_button()
	elif what == NOTIFICATION_RESIZED:
		_fit_delete_button()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		_undo_button.text = tr("Undo")
		_compare_button.text = tr("Compare")
		_commit_anyway.text = tr("Commit anyway")
		_commit_anyway.tooltip_text = tr("Skips pre-commit and commit-msg hooks")
		_commit_unsigned.text = tr("Commit unsigned")
		_commit_unsigned.tooltip_text = tr("Commits this once without signing")
		update_state()
	elif what == NOTIFICATION_EXIT_TREE or what == NOTIFICATION_WM_CLOSE_REQUEST:
		save_draft()


func set_session(value: RepoSession) -> void:
	if value == session:
		return
	if session != null:
		save_draft()
		session.opened.disconnect(_load_template)
		session.commit_template_loaded.disconnect(_on_template_loaded)
		session.job_finished.disconnect(_on_job_finished)
		session.job_cancelled.disconnect(_on_job_cancelled)
		session.head_message_loaded.disconnect(_on_head_message_loaded)
		session.status_changed.disconnect(update_state)
		session.operation_changed.disconnect(update_state)
		session.head_changed.disconnect(update_state)
		session.commit_undone.disconnect(suggest_message)
		session.identity_changed.disconnect(update_state)
		session.refreshing_changed.disconnect(_on_refreshing_changed)
		Core.library_changed.disconnect(_on_library_changed)
	session = value
	_group_id = -1
	_box_holds = -1
	_run_wait = 0
	_only_group = -1
	_identity_picker.session = value
	_identity_avatar.session = value
	if session != null:
		session.opened.connect(_load_template)
		session.commit_template_loaded.connect(_on_template_loaded)
		session.job_finished.connect(_on_job_finished)
		session.job_cancelled.connect(_on_job_cancelled)
		session.head_message_loaded.connect(_on_head_message_loaded)
		session.status_changed.connect(update_state)
		session.operation_changed.connect(update_state)
		session.head_changed.connect(update_state)
		session.commit_undone.connect(suggest_message)
		session.identity_changed.connect(update_state)
		session.refreshing_changed.connect(_on_refreshing_changed)
		Core.library_changed.connect(_on_library_changed)
	_restore_draft()
	if session != null and session.is_ready():
		_load_template()
	if is_node_ready():
		update_state()


func summary() -> String:
	return _summary.text


func body() -> String:
	return _body.text


func set_message(summary_text: String, body_text: String) -> void:
	_summary.text = summary_text
	_body.text = body_text
	update_state()


## Fills the message with `summary` and `body` unless the user wrote one.
func suggest_message(summary_text: String, body_text: String) -> void:
	if is_blank():
		set_message(summary_text, body_text)


## Whether the box holds no message of the user's: empty, or the untouched
## commit template.
func is_blank() -> bool:
	var summary_text: String = _summary.text.strip_edges()
	var body_text: String = _body.text.strip_edges()
	if summary_text.is_empty() and body_text.is_empty():
		return true
	return summary_text == _template[0].strip_edges() and body_text == _template[1].strip_edges()


## The commit message template, `[summary, body]` (for tests).
func template() -> PackedStringArray:
	return _template


## Whether Commit anyway shows (a hook rejected the last commit).
func can_commit_anyway() -> bool:
	return _commit_anyway.visible


## Commits again without hooks after a hook rejected the commit. Returns
## whether it started.
func commit_anyway(origin: Control = null) -> bool:
	_drop_empty_once_ticked()
	return can_commit_anyway() and _saved_first(commit_anyway.bind(origin)) and _submit_commit(origin, true)


## Whether Commit unsigned shows (signing failed on the last commit).
func can_commit_unsigned() -> bool:
	return _commit_unsigned.visible


## Commits again without signing (`-c commit.gpgsign=false`) after signing
## failed, skipping hooks if the failed commit did. Returns whether it
## started.
func commit_unsigned(origin: Control = null) -> bool:
	_drop_empty_once_ticked()
	return can_commit_unsigned() and _saved_first(commit_unsigned.bind(origin)) \
			and _submit_commit(origin, _skipped_hooks, true)


## Saves the unsent message for this worktree (an empty box or the
## untouched template removes it). While amending it is the message set
## aside; while a merge or cherry-pick is committed nothing changes.
func save_draft() -> void:
	_draft_timer.stop()
	if _draft_key.is_empty() or not is_node_ready():
		return
	var summary_text: String = _summary.text
	var body_text: String = _body.text
	if _amending:
		summary_text = _draft_summary
		body_text = _draft_body
	elif session != null and session.commit_mode() in ["merge", "cherry_pick"]:
		return
	elif is_blank() or _grouped():
		# With groups, their messages are saved with them.
		summary_text = ""
		body_text = ""
	var error: String = Core.set_commit_draft(_draft_key, summary_text, body_text)
	if not error.is_empty():
		push_warning("Could not save the commit message draft: %s" % error)


## Puts the saved draft of the session's worktree in the box, else empties
## it (the template follows once it is read).
func _restore_draft() -> void:
	_draft_key = session.repo_path() if session != null else ""
	_template = PackedStringArray(["", ""])
	if not is_node_ready():
		return
	var draft: PackedStringArray = Core.commit_draft(_draft_key) if not _draft_key.is_empty() else PackedStringArray()
	if draft.size() == 2:
		set_message(draft[0], draft[1])
	else:
		set_message("", "")


func _load_template() -> void:
	if session != null:
		session.load_commit_template()


## Shows the new template in a blank box (one holding the old template too).
func _on_template_loaded(summary_text: String, body_text: String) -> void:
	var blank: bool = is_blank()
	_template = PackedStringArray([summary_text, body_text])
	if blank and not _amending and (session == null or not session.commit_mode() in ["merge", "cherry_pick"]):
		set_message(summary_text, body_text)


## The summary's character count (for tests): shown past 50 characters.
func summary_count() -> Label:
	return _summary_count


## The undo strip (for tests): shown, with what it says.
func undo_strip() -> HBoxContainer:
	return _undo_strip


## The undo strip's Delete button (for tests).
func delete_merged_button() -> Button:
	return _delete_button


func undo_text() -> String:
	return _undo_label.text if _undo_strip.visible else ""


## The undo strip's Compare (for tests).
func undo_compare_button() -> Button:
	return _compare_button


func is_amend() -> bool:
	return _amending


func can_amend() -> bool:
	return amend_block_reason().is_empty()


## Why the last commit cannot be amended now (English, translated where
## shown), or "".
func amend_block_reason() -> String:
	if session == null or not session.is_ready():
		return "Loading the repository"
	if _job >= 0:
		return "Wait for the commit"
	if _amending or _message_job >= 0:
		return "Already amending"
	if String(session.status().get("oid", "")).is_empty():
		return "No commits yet"
	return "" if session.operation().is_empty() else "Finish the operation in progress first"


## The last commit as an amend target (`{hash, subject}`), or {} without one.
## The subject is known only while it can be undone; the message read by
## `begin_amend` fills it in.
func amend_target() -> Dictionary:
	var head: String = String(session.status().get("oid", "")) if session != null else ""
	if head.is_empty():
		return {}
	return {"hash": head, "subject": String(session.undoable_commit().get("subject", ""))}


## Whether Commit empty can run.
func can_commit_empty() -> bool:
	return session != null and _job < 0 and empty_block_reason().is_empty()


## Why Commit empty is disabled, or "".
func empty_block_reason() -> String:
	if session == null:
		return tr("No repository")
	if needs_identity():
		return tr(IDENTITY_MISSING)
	var why: String = session.commit_empty_block_reason()
	if not why.is_empty():
		return tr(why)
	return "" if _has_summary() else tr("Write a summary")


## Whether Commit empty applies: not while amending, finishing an operation
## or committing groups.
func offers_empty() -> bool:
	return session != null and not _amending and not _grouped() and session.commit_mode() == "normal"


## Commits the message with no changes in it (`git commit --allow-empty`),
## only with nothing ticked. Returns whether it started.
func commit_empty(origin: Control = null) -> bool:
	if not offers_empty() or not can_commit_empty():
		return false
	_only_group = -1
	_push_after = false
	_empty = true
	return _submit_commit(origin)


## Files ticked since an empty commit failed: Commit anyway and Commit
## unsigned then commit those.
func _drop_empty_once_ticked() -> void:
	if session != null and session.picked_count() > 0:
		_empty = false


## Whether the box holds a summary of the user's (an untouched template's is
## not one, unless amending).
func _has_summary() -> bool:
	var text: String = _summary.text.strip_edges()
	return not text.is_empty() and (_amending or text != _template[0].strip_edges())


## Turned on or off in any worktree of the repository, Sign off shows in
## the button's tooltip.
func _on_library_changed(_error: String) -> void:
	update_state()


func begin_amend(target: Dictionary) -> void:
	if not can_amend() or String(target.get("hash", "")) != String(session.status().get("oid", "")):
		return
	_draft_summary = _summary.text
	_draft_body = _body.text
	_amend_head = String(target["hash"])
	_amend_subject = String(target.get("subject", ""))
	_amending = true
	_output.hide()
	_commit_anyway.hide()
	_commit_unsigned.hide()
	_message_job = session.begin_amend(_amend_head)
	if _message_job < 0:
		cancel_amend()
		_show_error({"title": "Could not load the commit message"})
	update_state()


func cancel_amend() -> void:
	if not _amending or is_busy():
		return
	_amending = false
	_amend_confirm.hide()
	if session != null:
		session.cancel_amend()
	_amend_head = ""
	_amend_subject = ""
	set_message(_draft_summary, _draft_body)
	_draft_summary = ""
	_draft_body = ""
	_output.hide()
	_commit_anyway.hide()
	_commit_unsigned.hide()


func is_busy() -> bool:
	return _job >= 0


func output_text() -> String:
	return _output.text if _output.visible else ""


func can_commit() -> bool:
	return session != null and _job < 0 and block_reason().is_empty()


## Whether Commit and push can run: the commit can, and the branch can be
## pushed after it without a force push.
func can_commit_push() -> bool:
	return can_commit() and not needs_identity() and push_block_reason().is_empty()


## Why Commit and push is disabled, or "".
func push_block_reason() -> String:
	if needs_identity():
		return tr(IDENTITY_MISSING)
	var why: String = block_reason()
	if not why.is_empty():
		return why
	if session.default_remote().is_empty():
		return tr("No remote (Repository → Remotes…)")
	if session.current_branch().is_empty():
		return tr("No branch checked out")
	if _amending and session.amend_requires_force_push():
		return tr("Amending a pushed commit needs a force push")
	return ""


## Why the commit button is disabled, or "".
func block_reason() -> String:
	if session == null:
		return tr("No repository")
	if _amending:
		if _amend_head != String(session.status().get("oid", "")):
			return tr("HEAD changed: restart amend")
		if _message_job >= 0:
			return tr("Loading the commit message")
		if not session.operation().is_empty():
			return tr("Finish the operation in progress first")
	if _grouped():
		return _run_block_reason()
	var reason: String = session.commit_block_reason(_amending)
	if reason == "Resolve conflicts first":
		return _resolve_reason()
	if not reason.is_empty():
		return tr(reason)
	return "" if _has_summary() else tr("Write a summary")


## What the button commits: "Commit to main" when it takes every file whole
## and shown, else "Commit 2 of 5 files (1 partly, 3 hidden) to main";
## "Save amended commit (2 of 5 files)", "Commit merge into main"...
## `with_branch` false leaves out "to main" (when the text does not fit).
func button_text(with_branch: bool = true) -> String:
	var mode: String = session.commit_mode() if session != null else "normal"
	if mode == "merge":
		var into: String = session.current_branch()
		return tr("Commit merge into %s") % into if with_branch and not into.is_empty() else tr("Commit merge")
	if mode == "cherry_pick":
		return tr("Commit cherry-pick") if session.operation() == "cherry_pick" else tr("Commit revert")
	if _grouped():
		var count: int = session.commit_run_count()
		var groups: String = tr("1 group") if count == 1 else tr("%d groups") % count
		var to: String = session.current_branch() if with_branch else ""
		return tr("Commit %s") % groups if to.is_empty() else tr("Commit %s to %s") % [groups, to]
	var counts: Dictionary = session.pick_summary() if session != null else {}
	if _amending:
		var parts: PackedStringArray = _count_parts(counts)
		return tr("Save amended commit") if parts.is_empty() 				else tr("Save amended commit (%s)") % ", ".join(parts)
	var files: String = count_text(counts)
	var branch: String = session.current_branch() if session != null and with_branch else ""
	if branch.is_empty():
		return tr("Commit") if files.is_empty() else tr("Commit %s") % files
	return tr("Commit to %s") % branch if files.is_empty() else tr("Commit %s to %s") % [files, branch]


## "2 of 5 files (1 partly, 3 hidden)" from `RepoSession.pick_summary()`, or
## "" when the commit takes every file whole and shown (or nothing).
static func count_text(counts: Dictionary) -> String:
	var parts: PackedStringArray = _count_parts(counts)
	if parts.is_empty():
		return ""
	var files: String = parts[0]
	parts.remove_at(0)
	return files if parts.is_empty() else "%s (%s)" % [files, ", ".join(parts)]


## ["2 of 5 files", "1 partly", "3 hidden"], each only when it says something
## the check boxes in view do not; [] when nothing is picked.
static func _count_parts(counts: Dictionary) -> PackedStringArray:
	var total: int = int(counts.get("total", 0))
	var picked: int = int(counts.get("picked", 0))
	var partly: int = int(counts.get("partly", 0))
	var hidden_count: int = int(counts.get("hidden", 0))
	var parts: PackedStringArray = []
	if picked == 0 or (picked == total and partly == 0 and hidden_count == 0):
		return parts
	if picked < total:
		parts.append(String(TranslationServer.translate("%d of %d files")) % [picked, total])
	else:
		parts.append(String(TranslationServer.translate("1 file")) if picked == 1
				else String(TranslationServer.translate("%d files")) % picked)
	if partly > 0:
		parts.append(String(TranslationServer.translate("%d partly")) % partly)
	if hidden_count > 0:
		parts.append(String(TranslationServer.translate("1 hidden")) if hidden_count == 1
				else String(TranslationServer.translate("%d hidden")) % hidden_count)
	return parts


## The button's text, without "to <branch>" when the whole text does not fit
## (the counts matter more; the branch shows in the branch button). The
## button trims what is still too long with an ellipsis.
func _fitted_button_text() -> String:
	var full: String = button_text()
	var short: String = button_text(false)
	return full if full == short or _fits_button(full) else short


func _fits_button(text: String) -> bool:
	var font: Font = _commit_button.get_theme_font(&"font")
	var font_size: int = _commit_button.get_theme_font_size(&"font_size")
	var room: float = _commit_button.size.x - _commit_button.get_theme_stylebox(&"normal").get_minimum_size().x
	if _commit_button.icon != null:
		var icon_width: float = float(_commit_button.icon.get_width())
		var max_width: int = _commit_button.get_theme_constant(&"icon_max_width")
		if max_width > 0:
			icon_width = minf(icon_width, float(max_width))
		room -= icon_width + float(_commit_button.get_theme_constant(&"h_separation"))
	return font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x <= room


## The reason shown under the button, or "".
func reason_text() -> String:
	return _reason.text if _reason.visible else ""


## "Resolve login.rs first", or "Resolve 2 conflicted files first".
func _resolve_reason() -> String:
	var left: int = int(session.operation_info().get("conflicts", 0))
	if left != 1:
		return tr("Resolve %d conflicted files first") % left if left > 1 else tr("Resolve conflicts first")
	# Conflicted files are listed first, among the resolved ones.
	for row: Dictionary in session.change_rows(0, int(session.operation_info().get("resolved", 0)) + 1):
		if bool(row.get("conflicted", false)):
			return tr("Resolve %s first") % String(row["path"]).get_file()
	return tr("Resolve conflicts first")


func focus_summary() -> void:
	if _greyed:
		return
	_summary.grab_focus()
	_summary.caret_column = _summary.text.length()


func update_state() -> void:
	if not is_node_ready():
		return
	var mode: String = session.commit_mode() if session != null else "normal"
	if _amending and not is_busy() and (session == null or mode != "normal" \
			or _amend_head != String(session.status().get("oid", ""))):
		cancel_amend()
		return
	_sync_group()
	_amend_header.visible = _amending
	_amend_hint.visible = _amending
	_amend_hint.text = tr("Unchecked changes will remain uncommitted. Cancel keeps your file edits.")
	_amend_warning.visible = _amending and session != null and session.amend_requires_force_push()
	_amend_warning.text = tr("This commit has been pushed. Amending rewrites history and will require a force push.")
	_amend_title.text = tr("Amending “%s”") % _amend_subject if not _amend_subject.is_empty() else tr("Amending…")
	_amend_title.tooltip_text = _amend_title.text
	_cancel_amend.text = tr("Cancel")
	_cancel_amend.disabled = is_busy()
	var editable: bool = not is_busy() and not (_amending and _message_job >= 0) and not (ungrouped and _grouped())
	_summary.editable = editable
	_body.editable = editable
	_set_greyed(ungrouped and _grouped())
	_fill_operation_message(mode)
	_update_summary_count()
	_update_undo_strip()
	_update_identity()
	if needs_identity():
		# The button is the fix: it opens Commit as….
		_commit_button.disabled = _identity_job >= 0
		_commit_button.icon = AppTheme.icon(&"User")
		_commit_button.text = tr("Set name and email…")
		_commit_button.tooltip_text = tr(IDENTITY_MISSING)
		_show_more_button(false)
		_reason.hide()
		return
	_show_more_button(true)
	_commit_button.disabled = not can_commit()
	# Amend… and Commit empty wait in the menu while the button is greyed.
	_more_button.disabled = _job >= 0
	_more_button.theme_type_variation = &"SplitMenuButtonQuiet" if _commit_button.disabled else &"SplitMenuButton"
	_more_button.tooltip_text = tr("More")
	_commit_button.icon = AppTheme.icon(&"GitMerge") if mode == "merge" else Actions.icon(&"changes.commit")
	if _job >= 0:
		_commit_button.text = tr("Amending…") if _amending else tr("Committing…")
	else:
		_commit_button.text = _fitted_button_text()
	var why: String = block_reason() if _job < 0 else ""
	var fact: String = why
	if why.is_empty() and _amending and session != null:
		fact = tr("%d included file(s)") % session.picked_count()
	var signed_off: String = tr("Signed off") if session != null and session.sign_off() else ""
	_commit_button.tooltip_text = TooltipCard.text_for(button_text(), Actions.shortcut_text(&"changes.commit"),
			PackedStringArray([fact, signed_off]))
	_reason.text = why
	_reason.visible = not why.is_empty() and mode in ["merge", "cherry_pick"]


# --- Commit groups --------------------------------------------------------------

## Whether the box speaks for commit groups now: the chips show.
func _grouped() -> bool:
	return _group_id >= 0 and session != null and not _amending and not session.commit_groups_hidden()


## Greys the message fields while the Ungrouped chip is picked: dim, not
## focusable (the focus moves off them).
func _set_greyed(value: bool) -> void:
	if value == _greyed:
		return
	_greyed = value
	for field: Control in [_summary, _body]:
		if value and field.has_focus():
			field.release_focus()
		field.focus_mode = Control.FOCUS_NONE if value else Control.FOCUS_ALL
	_body.theme_type_variation = &"CommitBodyGreyed" if value else &""
	_update_summary_count()


## Follows the selected group: its message goes in the box when another is
## picked (empty while Ungrouped is picked); back to one commit, the box
## keeps the group left's message.
func _sync_group() -> void:
	if session == null or not session.is_ready() or session.commit_groups_hidden() or _amending:
		return
	var group: Dictionary = session.selected_commit_group()
	if not session.commit_groups().is_empty():
		_group_id = int(group.get("id", -1))
		var want: int = -2 if ungrouped else _group_id
		if _box_holds != want:
			_box_holds = want
			if ungrouped:
				_load_message("", "")
			else:
				_load_message(String(group.get("summary", "")), String(group.get("body", "")))
	elif _group_id >= 0:
		_group_id = -1
		_box_holds = -1
		var summary_text: String = String(group.get("summary", ""))
		var body_text: String = String(group.get("body", ""))
		if summary_text.is_empty() and body_text.is_empty():
			_load_message(_template[0], _template[1])
		else:
			_load_message(summary_text, body_text)


func _load_message(summary_text: String, body_text: String) -> void:
	_loading_message = true
	_summary.text = summary_text
	_body.text = body_text
	_loading_message = false
	_update_summary_count()


func _on_message_typed() -> void:
	if _loading_message or not _grouped() or ungrouped:
		return
	session.set_commit_group_message(_group_id, _summary.text, _body.text)
	group_message_changed.emit()


## Writes the box's message into the selected group (also with one group:
## New commit group keeps it with group 1).
func store_group_message() -> void:
	if session == null or _amending or (ungrouped and _grouped()):
		return
	var group: Dictionary = session.selected_commit_group()
	if group.is_empty():
		return
	var blank: bool = is_blank()
	session.set_commit_group_message(int(group["id"]), "" if blank else _summary.text, "" if blank else _body.text)


## The message the commit takes: the box's, or with Ungrouped picked the
## selected group's own.
func _message() -> PackedStringArray:
	if _grouped() and ungrouped:
		var group: Dictionary = session.selected_commit_group()
		return PackedStringArray([String(group.get("summary", "")), String(group.get("body", ""))])
	return PackedStringArray([_summary.text, _body.text])


## Why the groups cannot be committed as a run, or "".
func _run_block_reason() -> String:
	if _run_wait > 0:
		return tr("Reading the changes")
	var reason: String = session.commit_block_reason(false)
	if not reason.is_empty() and reason != "Nothing included":
		return tr(reason)
	var message: PackedStringArray = _message()
	var block: Dictionary = session.commit_run_block(message[0], message[1])
	match String(block.get("kind", "")):
		"nothing":
			return tr("Nothing included")
		"no_message":
			return tr("Write a summary for group %d") % _group_number(int(block["group"]))
	return ""


func _group_number(id: int) -> int:
	for group: Dictionary in session.commit_groups():
		if int(group["id"]) == id:
			return int(group["number"])
	return 0


## Commits group `id` alone (Commit this group only). Returns whether it
## started.
func commit_group_only(id: int, origin: Control = null) -> bool:
	if needs_identity():
		open_identity()
		return false
	_only_group = id
	_push_after = false
	_empty = false
	if not can_commit_group_only():
		_only_group = -1
		return false
	return _saved_first(commit_group_only.bind(id, origin)) and _submit_commit(origin)


## Whether Commit this group only can commit `group` (a row of
## `RepoSession.commit_groups()`; empty: the one `_only_group` names, else
## the selected one).
func can_commit_group_only(group: Dictionary = {}) -> bool:
	return session != null and _job < 0 and _grouped() and not needs_identity() \
			and group_only_block_reason(group).is_empty()


## Why Commit this group only cannot commit the group it acts on (the one
## `_only_group` names, else the selected one), or "".
func group_only_block_reason(group: Dictionary = {}) -> String:
	if session == null:
		return tr("No repository")
	if _run_wait > 0:
		return tr("Reading the changes")
	var reason: String = session.commit_block_reason(false)
	if not reason.is_empty() and reason != "Nothing included":
		return tr(reason)
	var id: int = int(group.get("id", _only_group if _only_group >= 0 else _group_id))
	if id == _group_id:
		if _message()[0].strip_edges().is_empty():
			return tr("Write a summary")
		return ""
	for row: Dictionary in session.commit_groups():
		if int(row["id"]) == id and String(row["summary"]).strip_edges().is_empty():
			return tr("Write a summary for group %d") % int(row["number"])
	return ""


func _wait_for_refresh() -> void:
	_run_wait = 2 if session.status_refreshing() else 1
	# Never stuck: a refresh that never comes ends the wait.
	get_tree().create_timer(3.0).timeout.connect(func() -> void:
		if _run_wait > 0:
			_run_wait = 0
			update_state())


func _on_refreshing_changed() -> void:
	if _run_wait == 0 or session == null:
		return
	var refreshing: bool = session.status_refreshing()
	if _run_wait == 1 and refreshing:
		_run_wait = 2
	elif _run_wait == 2 and not refreshing:
		_run_wait = 0
		update_state()


# --- Commit identity ------------------------------------------------------------

## The summary's lead: the avatar button and a divider, in the room the
## field's `CommitSummary` style leaves at its left edge.
func _build_identity_lead() -> void:
	_summary.theme_type_variation = &"CommitSummary"
	_identity_lead.name = "IdentityLead"
	_identity_lead.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_identity_lead.add_theme_constant_override(&"separation", 0)
	_identity_lead.set_anchors_and_offsets_preset(Control.PRESET_LEFT_WIDE)
	_identity_button.name = "IdentityButton"
	_identity_button.theme_type_variation = &"SmallIconButton"
	_identity_button.focus_mode = Control.FOCUS_ALL
	_identity_button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_identity_button.icon_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_identity_button.pressed.connect(func() -> void:
		Actions.run_action(&"changes.commit_identity", _identity_button))
	_identity_button.resized.connect(_center_avatar)
	_identity_avatar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_identity_button.add_child(_identity_avatar)
	_identity_lead.add_child(_identity_button)
	var divider: VSeparator = VSeparator.new()
	divider.theme_type_variation = &"FilterFieldDivider"
	divider.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_identity_lead.add_child(divider)
	_summary.add_child(_identity_lead)
	_identity_picker.chosen.connect(_use_identity)
	_identity_picker.profile_chosen.connect(func(id: String) -> void:
		_start_identity_job(session.link_profile(id)))
	# A profile renamed or applied elsewhere changes the card's text.
	Core.identities_loaded.connect(func() -> void:
		if session != null:
			_update_identity())
	add_child(_identity_picker)


func _center_avatar() -> void:
	_identity_avatar.size = Vector2(_identity_avatar.diameter, _identity_avatar.diameter)
	_identity_avatar.position = ((_identity_button.size - _identity_avatar.size) / 2.0).round()


## Who the worktree commits as (`RepoSession.commit_identity`).
func identity() -> Dictionary:
	return session.commit_identity() if session != null else {}


## Whether git has no name and email here and that is what stops Commit.
func needs_identity() -> bool:
	return session != null and _job < 0 and session.commit_block_reason(_amending) == IDENTITY_MISSING


## Where the identity is set, as its card says: the commit profile in effect
## and how ("Work · Folder C:/work", "Personal · Global setting"), else
## "Global setting", "This repository", an included file's name….
static func identity_source_text(info: Dictionary, profile: Dictionary = {}) -> String:
	if not profile.is_empty():
		var how: String = String(profile.get("how", ""))
		var text: String = String(TranslationServer.translate(PROFILE_HOW.get(how, "%s")))
		return text % [profile["label"], profile["folder"]] if how == "folder" else text % String(profile["label"])
	var source: String = String(info.get("source", ""))
	if source == "include":
		return String(info.get("source_file", ""))
	return String(TranslationServer.translate(IDENTITY_SOURCES.get(source, "")))


## The avatar button: who commits, or a warning without a name and email.
func _update_identity() -> void:
	var info: Dictionary = identity()
	var loaded: bool = bool(info.get("loaded", false))
	var missing: bool = bool(info.get("missing", false))
	_identity_lead.visible = loaded
	_identity_button.disabled = _identity_job >= 0
	_identity_avatar.visible = loaded and not missing
	_identity_button.icon = AppTheme.tintable_icon(&"StatusWarning") if missing else null
	if missing:
		_identity_button.add_theme_color_override(&"icon_normal_color", get_theme_color(&"warning_color", FormDialog.THEME_TYPE))
		_identity_button.tooltip_text = TooltipCard.text_for(tr(IDENTITY_MISSING),
				Actions.shortcut_text(&"changes.commit_identity"))
		return
	_identity_button.remove_theme_color_override(&"icon_normal_color")
	_identity_avatar.person = String(info.get("name", ""))
	_identity_avatar.email = String(info.get("email", ""))
	_identity_button.tooltip_text = TooltipCard.text_for(String(info.get("name", "")),
			Actions.shortcut_text(&"changes.commit_identity"),
			PackedStringArray([String(info.get("email", "")), identity_source_text(info, session.commit_profile() if session != null else {})]))


## Commit as…: the identities in use, over the commit row.
func open_identity() -> void:
	if session == null or not is_visible_in_tree():
		return
	var info: Dictionary = identity()
	var current: Dictionary = {}
	if not bool(info.get("missing", true)):
		current = {"name": info["name"], "email": info["email"],
				"profile": String(session.commit_profile().get("id", ""))}
	_identity_picker.open_above(_summary, current)


func identity_picker() -> IdentityPicker:
	return _identity_picker


func _use_identity(name_text: String, email: String, global: bool) -> void:
	_start_identity_job(session.use_identity(name_text, email, global))


func _start_identity_job(job: int) -> void:
	if job < 0:
		return
	_identity_job = job
	update_state()


## Commits (or amends) with the current message; with `push`, pushes the
## branch once the commit succeeds (Commit and push). Returns whether it
## started. The progress shows on `origin`, else on the button.
func commit(origin: Control = null, push: bool = false) -> bool:
	if needs_identity():
		open_identity()
		return false
	if not can_commit() or (push and not can_commit_push()):
		return false
	_only_group = -1
	_push_after = push
	_empty = false
	if not _saved_first(commit.bind(origin, push)):
		return false
	if _amending and session.amend_requires_force_push():
		ask_amend_pushed(origin)
		return false
	return _submit_commit(origin)


## Asks before amending a pushed commit; Save amended commit commits.
func ask_amend_pushed(origin: Control) -> void:
	_confirm_origin = origin
	_amend_confirm.begin("Amend pushed commit", "Save amended commit",
			func(_values: Dictionary) -> void: _submit_commit(_confirm_origin))
	_amend_confirm.narrow()
	_amend_confirm.set_ok_icon(AppTheme.icon(&"GitAmend"))
	_amend_confirm.add_subject(&"GitCommit", RepoOps.commit_name(_amend_head, _amend_subject),
			[{"text": tr("Pushed"), "tone": &"warning"}])
	_amend_confirm.add_note("Needs a force push.")
	_amend_confirm.open()


## The ▾ joined to the commit button's right edge: its menu, opening above
## it, holds Commit and push, Commit empty, Amend… and Sign off.
func _build_more_button() -> void:
	var row: HBoxContainer = HBoxContainer.new()
	row.name = "CommitRow"
	row.add_theme_constant_override(&"separation", 0)
	_commit_button.add_sibling(row)
	_commit_button.reparent(row)
	_commit_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_more_button = Button.new()
	_more_button.name = "CommitMore"
	_more_button.icon = AppTheme.ARROW_DOWN
	_more_button.theme_type_variation = &"SplitMenuButton"
	_more_button.pressed.connect(open_more_menu)
	row.add_child(_more_button)
	_more_menu = ActionMenu.new()
	add_child(_more_menu)


func _show_more_button(shown: bool) -> void:
	_more_button.visible = shown
	_commit_button.theme_type_variation = &"SplitPrimaryButton" if shown else &"PrimaryButton"


## Opens the ▾'s menu above the commit button, right-aligned with the ▾.
func open_more_menu() -> void:
	var ids: Array = [&"changes.commit_push", &"changes.commit_empty"]
	if _grouped():
		ids.push_front(&"changes.commit_group_only")
	if not _amending:
		ids.append_array([&"", &"commit.amend"])
	ids.append_array([&"", &"changes.sign_off"])
	if _more_menu.fill(ids) == 0:
		return
	_more_menu.reset_size()
	var right: Vector2 = _more_button.get_screen_position() + Vector2(_more_button.size.x, 0.0)
	var left_x: float = maxf(_commit_button.get_screen_position().x, right.x - float(_more_menu.size.x))
	_more_menu.open_at(Vector2(left_x, right.y - float(_more_menu.size.y)))


## The ▾ joined to the commit button and its menu (for tests and screenshots).
func more_button() -> Button:
	return _more_button


func more_menu() -> ActionMenu:
	return _more_menu


## Whether the commit can start now: none of the files it takes has unsaved
## edits, and none at all while it goes on picking or reverting commits.
## Else `run` runs once the question about them is answered.
func _saved_first(run: Callable) -> bool:
	if unsaved == null:
		return true
	if session.commit_mode() == "cherry_pick":
		if session.unsaved_in_reach("worktree", PackedStringArray()).is_empty():
			return true
		unsaved.clear("worktree", PackedStringArray(), run)
		return false
	var files: PackedStringArray = session.unsaved_in_commit(_only_group)
	if files.is_empty():
		return true
	unsaved.before_action(run, files)
	return false


func _submit_commit(origin: Control = null, skip_hooks: bool = false, unsigned: bool = false) -> bool:
	# A group picked a moment ago: its message, not the one the box still
	# shows until `selection_changed` arrives.
	_sync_group()
	var can: bool = can_commit_empty() if _empty else can_commit() if _only_group < 0 else can_commit_group_only()
	if not can or (_amending and not session.is_amending()):
		return false
	_output.hide()
	_commit_anyway.hide()
	_commit_unsigned.hide()
	_skipped_hooks = skip_hooks
	var message: PackedStringArray = _message()
	if _empty:
		_job = session.commit_empty(message[0], message[1], skip_hooks, unsigned)
	elif _only_group >= 0:
		_job = session.commit_group_only(_only_group, message[0], message[1], skip_hooks, unsigned)
	elif unsigned:
		_job = session.commit_unsigned(message[0], message[1], skip_hooks)
	elif skip_hooks:
		_job = session.commit_skipping_hooks(message[0], message[1], _amending)
	else:
		_job = session.commit(message[0], message[1], _amending)
	if feedback != null:
		feedback.track(session, _job, "Amending" if _amending else "Committing", "",
				origin if origin != null else _commit_button, func(_ok: bool) -> void: update_state())
	update_state()
	return _job >= 0


## git's message for the merge or cherry-pick being committed, once per
## operation, unless the user already wrote one.
func _fill_operation_message(mode: String) -> void:
	if not mode in ["merge", "cherry_pick"]:
		if not _filled_for.is_empty():
			_filled_for = ""
			_clear_filled_message()
		return
	var info: Dictionary = session.operation_info()
	var key: String = "%s:%s" % [info.get("kind", ""), info.get("other_oid", "")]
	if key == _filled_for:
		return
	_filled_for = key
	_clear_filled_message()
	var message: String = String(info.get("message", "")).strip_edges()
	var cut: int = message.find("\n")
	var summary_text: String = message if cut < 0 else message.left(cut)
	var body_text: String = "" if cut < 0 else message.substr(cut + 1).strip_edges()
	suggest_message(summary_text.strip_edges(), body_text)
	_filled_message = PackedStringArray([_summary.text, _body.text])


## Empties the box when it still holds the message an operation filled in
## (after an abort, or before the next operation's).
func _clear_filled_message() -> void:
	var filled: PackedStringArray = _filled_message
	_filled_message = PackedStringArray(["", ""])
	if filled != _filled_message and _summary.text == filled[0] and _body.text == filled[1]:
		set_message(_template[0], _template[1])


## "58" at the summary's right edge past 50 characters, in the warning colour
## past 72; the field makes room for it while it shows.
func _update_summary_count() -> void:
	var length: int = _summary.text.length()
	var shown: bool = length > SUMMARY_COUNT_FROM
	_summary_count.visible = shown
	var field: StringName = &"CommitSummaryCounted" if shown else &"CommitSummary"
	if _greyed:
		field = &"CommitSummaryGreyed"
	if _summary.theme_type_variation != field:
		_summary.theme_type_variation = field
	if not shown:
		return
	_summary_count.text = str(length)
	var count: StringName = &"CommitSummaryCountLong" if length > SUMMARY_LONG_FROM else &"CommitSummaryCount"
	if _summary_count.theme_type_variation != count:
		_summary_count.theme_type_variation = count


## The last unpushed commit: a commit or merge icon, its subject and Undo;
## after a rebase made here, the rebase ("Rebased topic onto main"). After a
## rebase or history edit, Compare shows the branch before and after. After
## a merge into the default branch, Delete offers to delete the branch it
## brought in; a fast-forward to a pushed branch has no commit to undo, so
## the strip says "Fast-forwarded main to topic" with Delete alone.
func _update_undo_strip() -> void:
	var commit_info: Dictionary = session.undoable_commit() if session != null else {}
	var merged: Dictionary = session.merged_branch() if session != null else {}
	_undo_strip.visible = (not commit_info.is_empty() or not merged.is_empty()) and _job < 0
	_delete_button.visible = not merged.is_empty()
	if not merged.is_empty():
		_delete_button.text = tr("Delete %s") % String(merged["branch"])
		_delete_button.tooltip_text = Actions.tooltip(&"branch.delete_merged")
		_fit_delete_button()
	_undo_button.visible = not commit_info.is_empty()
	if commit_info.is_empty():
		if not merged.is_empty():
			_undo_icon.texture = AppTheme.icon(&"GitMerge")
			_undo_label.text = tr("Fast-forwarded %s to %s") % [String(merged["into"]), String(merged["branch"])]
			_undo_label.tooltip_text = _undo_label.text
			_compare_button.visible = false
		return
	var run: Dictionary = session.group_run_undo()
	if not run.is_empty():
		_undo_icon.texture = AppTheme.icon(&"GitCommit")
		var landed: int = int(run["landed"])
		_undo_label.text = tr("Committed %d groups") % landed if int(run["stopped"]) < 0 \
				else tr("Committed %d of %d groups") % [landed, int(run["total"])]
		_undo_label.tooltip_text = _undo_label.text
		_undo_button.tooltip_text = Actions.tooltip(&"commit.undo")
		_compare_button.visible = false
		return
	var merge: bool = bool(commit_info.get("merge", false))
	var onto: String = String(commit_info.get("rebase_onto", ""))
	var rewrite: String = String(commit_info.get("rewrite", ""))
	_undo_icon.texture = AppTheme.icon(&"GitRebase" if not onto.is_empty() else &"GitMerge" if merge else &"GitCommit")
	var reset: bool = not String(commit_info.get("reset", "")).is_empty()
	var run_kind: String = String(commit_info.get("run", ""))
	if not run_kind.is_empty():
		var run_icons: Dictionary[String, StringName] = {"revert": &"GitRevert", "am": &"Load"}
		var run_texts: Dictionary[String, String] = {"revert": "Reverted %d commits", "am": "Applied %d patches"}
		_undo_icon.texture = AppTheme.icon(run_icons.get(run_kind, &"GitCherryPick"))
		_undo_label.text = tr(run_texts.get(run_kind, "Cherry-picked %d commits")) % int(commit_info.get("run_count", 0))
	elif reset:
		_undo_icon.texture = AppTheme.icon(&"GitReset")
		var head: String = session.current_branch()
		_undo_label.text = tr("Reset %s to “%s”") % [head if not head.is_empty() else "HEAD", onto]
	elif rewrite == "absorb":
		_undo_label.text = _absorbed_text(commit_info)
	elif rewrite == "move" and int(commit_info.get("rewrite_commits", 0)) > 1:
		_undo_label.text = tr("Moved %d commits") % int(commit_info["rewrite_commits"])
	elif not rewrite.is_empty():
		_undo_label.text = tr(REWRITE_DONE.get(rewrite, "Edited “%s”")) % String(commit_info.get("rewrite_subject", ""))
	elif onto.is_empty():
		_undo_label.text = String(commit_info["subject"])
	else:
		_undo_label.text = tr("Rebased %s onto %s") % [session.current_branch(), onto]
	_undo_label.tooltip_text = _undo_label.text
	_undo_button.tooltip_text = Actions.tooltip(&"commit.undo")
	_compare_button.visible = not String(commit_info.get("versions_before", "")).is_empty()
	_compare_button.tooltip_text = Actions.tooltip(&"commit.compare_versions")


## Delete names the branch in full when it fits in half the box, and
## shortens it with an ellipsis past that (the summary takes the rest). It
## follows the box's width, which the strip's buttons never set.
func _fit_delete_button() -> void:
	if not _delete_button.visible:
		return
	var font: Font = _delete_button.get_theme_font(&"font")
	var text: float = font.get_string_size(_delete_button.text, HORIZONTAL_ALIGNMENT_LEFT, -1.0,
			_delete_button.get_theme_font_size(&"font_size")).x
	var icon: float = float(_delete_button.icon.get_width()) if _delete_button.icon != null else 0.0
	var frame: float = _delete_button.get_theme_stylebox(&"normal").get_minimum_size().x
	var full: float = ceilf(text + icon + _delete_button.get_theme_constant(&"h_separation") + frame)
	var width: float = minf(full, floorf(size.x * 0.5))
	if absf(_delete_button.custom_minimum_size.x - width) >= 1.0:
		_delete_button.custom_minimum_size.x = width


func _on_head_message_loaded(summary_text: String, body_text: String) -> void:
	if _message_job < 0:
		return
	_message_job = -1
	if not _amending:
		update_state()
		return
	if _amend_head != String(session.status().get("oid", "")):
		cancel_amend()
		return
	_amend_subject = summary_text
	set_message(summary_text, body_text)


func _on_job_finished(job: int, label: String, ok: bool, error: Dictionary) -> void:
	if job == _identity_job:
		_identity_job = -1
		if not ok:
			_show_error(error)
		update_state()
		return
	if job == _message_job:
		_message_job = -1
		if _amending and not ok:
			cancel_amend()
			_show_error(error)
		update_state()
		return
	if job != _job or label != COMMIT_LABEL:
		return
	_job = -1
	if ok:
		_only_group = -1
		_empty = false
		if _amending:
			cancel_amend()
		else:
			set_message(_template[0], _template[1])
		save_draft()
		committed.emit()
		if _push_after:
			_push_after = false
			push_requested.emit()
	else:
		_show_error(error)
		if _grouped() or _only_group >= 0:
			_wait_for_refresh()
	update_state()


func _on_job_cancelled(job: int, label: String) -> void:
	_on_job_finished(job, label, false, {"title": "Operation cancelled"})


func _show_error(error: Dictionary) -> void:
	var stderr: String = String(error.get("stderr", "")).strip_edges()
	_output.text = stderr if not stderr.is_empty() else tr(String(error.get("title", "Commit failed")))
	_output.show()
	_commit_anyway.visible = String(error.get("kind", "")) == "hook_rejected"
	# Amending unsigned is not offered (only a new commit or one finishing a
	# merge, cherry-pick or revert).
	_commit_unsigned.visible = String(error.get("kind", "")) == "signing_failed" and not _amending


func _apply_theme() -> void:
	_body.custom_minimum_size.y = float(get_theme_constant(&"body_height", THEME_TYPE))
	_output.custom_minimum_size.y = float(get_theme_constant(&"output_height", THEME_TYPE))
	# The count sits in the room the counted field adds inside its right margin.
	var margin: float = get_theme_stylebox(&"normal", &"LineEdit").get_margin(SIDE_RIGHT)
	_summary_count.offset_right = -margin
	_summary_count.offset_left = -margin - float(get_theme_constant(&"count_room", THEME_TYPE))
	# The avatar button fills the field's height inside its border, as wide
	# as the room the field leaves, less the divider.
	var room: float = float(get_theme_constant(&"identity_room", THEME_TYPE))
	var inset: float = float(get_theme_constant(&"identity_inset", THEME_TYPE))
	_identity_lead.offset_left = inset
	_identity_lead.offset_top = inset
	_identity_lead.offset_bottom = -inset
	_identity_button.custom_minimum_size.x = room - inset
	_identity_avatar.diameter = float(get_theme_constant(&"avatar_size", THEME_TYPE))
	_center_avatar()


## "Absorbed 5 changes into 2 commits", or "Absorbed “Fix login” into 2 commits".
func _absorbed_text(commit_info: Dictionary) -> String:
	var commits: int = int(commit_info.get("rewrite_commits", 0))
	var into: String = tr("1 commit") if commits == 1 else tr("%d commits") % commits
	var subject: String = String(commit_info.get("rewrite_subject", ""))
	if not subject.is_empty():
		return tr("Absorbed “%s” into %s") % [subject, into]
	var changes: int = int(commit_info.get("rewrite_changes", 0))
	return tr("Absorbed 1 change into %s") % into if changes == 1 			else tr("Absorbed %d changes into %s") % [changes, into]
