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
## warning colour past 72; it never blocks committing.
## When a pre-commit or commit-msg hook rejects the commit, Commit anyway
## under its output commits again without hooks. An empty box starts with
## `commit.template` (an untouched template counts as empty), and the unsent
## message is kept per worktree across restarts (`Core.commit_draft`).

## A commit or amend finished successfully.
signal committed()

## The undo strip after a history edit made here (`%s`: the commit's subject).
const REWRITE_DONE: Dictionary[String, String] = {
	"reword": "Reworded “%s”", "squash": "Squashed “%s”",
	"move_up": "Moved “%s” up", "move_down": "Moved “%s” down", "drop": "Dropped “%s”",
	"fold_in": "Folded changes into “%s”",
}
const THEME_TYPE: StringName = &"CommitBox"
const COMMIT_LABEL: String = "commit"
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
var _amend_confirm: ConfirmationDialog = ConfirmationDialog.new()
var _confirm_origin: Control = null
var _undo_strip: HBoxContainer = HBoxContainer.new()
var _undo_icon: TextureRect = TextureRect.new()
var _undo_label: Label = Label.new()
var _undo_button: Button = Button.new()
var _summary_count: Label = Label.new()
var _commit_anyway: Button = Button.new()
## The commit message template, `[summary, body]` (both empty: none).
var _template: PackedStringArray = PackedStringArray(["", ""])
## The worktree whose draft the box holds (`RepoSession.repo_path()`).
var _draft_key: String = ""
var _draft_timer: Timer = Timer.new()

@onready var _summary: LineEdit = %Summary
@onready var _body: TextEdit = %Body
@onready var _amend_header: HBoxContainer = %AmendHeader
@onready var _amend_title: Label = %AmendTitle
@onready var _cancel_amend: Button = %CancelAmend
@onready var _commit_button: Button = %CommitButton
@onready var _output: TextEdit = %Output


func _ready() -> void:
	_summary_count.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_summary_count.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_summary_count.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_summary_count.set_anchors_preset(Control.PRESET_RIGHT_WIDE)
	_summary_count.hide()
	_summary.add_child(_summary_count)
	_apply_theme()
	_commit_button.icon = Actions.icon(&"changes.commit")
	_summary.text_changed.connect(func(_t: String) -> void:
		update_state()
		_draft_timer.start())
	_summary.text_submitted.connect(func(_t: String) -> void: _body.grab_focus())
	_body.text_changed.connect(func() -> void:
		update_state()
		_draft_timer.start())
	_draft_timer.one_shot = true
	_draft_timer.wait_time = DRAFT_SAVE_DELAY
	_draft_timer.timeout.connect(save_draft)
	add_child(_draft_timer)
	_commit_anyway.text = tr("Commit anyway")
	_commit_anyway.tooltip_text = tr("Skips pre-commit and commit-msg hooks")
	_commit_anyway.size_flags_horizontal = Control.SIZE_SHRINK_END
	_commit_anyway.pressed.connect(func() -> void: _submit_commit(_commit_anyway, true))
	_commit_anyway.hide()
	_output.add_sibling(_commit_anyway)
	_cancel_amend.pressed.connect(func() -> void: Actions.run_action(&"changes.cancel_amend", _cancel_amend))
	_commit_button.pressed.connect(commit)
	_commit_button.resized.connect(func() -> void:
		if _job < 0:
			_commit_button.text = _fitted_button_text())
	_amend_hint.theme_type_variation = &"DimLabel"
	_amend_hint.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_amend_header.add_sibling(_amend_hint)
	_amend_warning.theme_type_variation = &"ErrorLabel"
	_amend_warning.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_amend_hint.add_sibling(_amend_warning)
	_amend_confirm.confirmed.connect(func() -> void: _submit_commit(_confirm_origin))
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
	_undo_strip.add_child(_undo_label)
	_undo_strip.add_child(_undo_button)
	_commit_button.add_sibling(_undo_strip)
	_reason.theme_type_variation = &"DimLabel"
	_reason.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_reason.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_reason.clip_text = true
	_reason.hide()
	_commit_button.add_sibling(_reason)
	_undo_strip.hide()
	if session != null:
		_restore_draft()
	update_state()


func _notification(what: int) -> void:
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		_undo_button.text = tr("Undo")
		_commit_anyway.text = tr("Commit anyway")
		_commit_anyway.tooltip_text = tr("Skips pre-commit and commit-msg hooks")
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
	session = value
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
	return can_commit_anyway() and _submit_commit(origin, true)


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
	elif is_blank():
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


func undo_text() -> String:
	return _undo_label.text if _undo_strip.visible else ""


func is_amend() -> bool:
	return _amending


func can_amend() -> bool:
	return session != null and session.is_ready() and not _amending and _job < 0 and _message_job < 0 \
			and not String(session.status().get("oid", "")).is_empty() and session.operation().is_empty()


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


func is_busy() -> bool:
	return _job >= 0


func output_text() -> String:
	return _output.text if _output.visible else ""


func can_commit() -> bool:
	return session != null and _job < 0 and block_reason().is_empty()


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
	var reason: String = session.commit_block_reason(_amending)
	if reason == "Resolve conflicts first":
		return _resolve_reason()
	if not reason.is_empty():
		return tr(reason)
	var summary_text: String = _summary.text.strip_edges()
	if summary_text.is_empty() or (summary_text == _template[0].strip_edges() and not _amending):
		return tr("Write a summary")
	return ""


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
	_amend_header.visible = _amending
	_amend_hint.visible = _amending
	_amend_hint.text = tr("Unchecked changes will remain uncommitted. Cancel keeps your file edits.")
	_amend_warning.visible = _amending and session != null and session.amend_requires_force_push()
	_amend_warning.text = tr("This commit has been pushed. Amending rewrites history and will require a force push.")
	_amend_title.text = tr("Amending “%s”") % _amend_subject
	_amend_title.tooltip_text = _amend_title.text
	_cancel_amend.text = tr("Cancel")
	_cancel_amend.disabled = is_busy()
	var editable: bool = not is_busy() and not (_amending and _message_job >= 0)
	_summary.editable = editable
	_body.editable = editable
	_fill_operation_message(mode)
	_update_summary_count()
	_update_undo_strip()
	_commit_button.disabled = not can_commit()
	_commit_button.icon = AppTheme.icon(&"GitMerge") if mode == "merge" else Actions.icon(&"changes.commit")
	if _job >= 0:
		_commit_button.text = tr("Amending…") if _amending else tr("Committing…")
	else:
		_commit_button.text = _fitted_button_text()
	var why: String = block_reason() if _job < 0 else ""
	var fact: String = why
	if why.is_empty() and _amending and session != null:
		fact = tr("%d included file(s)") % session.picked_count()
	_commit_button.tooltip_text = TooltipCard.text_for(button_text(), Actions.shortcut_text(&"changes.commit"),
			PackedStringArray([fact]))
	_reason.text = why
	_reason.visible = not why.is_empty() and mode in ["merge", "cherry_pick"]


## Commits (or amends) with the current message. Returns whether it started.
## The progress shows on `origin`, else on the button.
func commit(origin: Control = null) -> bool:
	if not can_commit():
		return false
	if _commits_unsaved():
		unsaved.before_action(func() -> void: commit(origin))
		return false
	if _amending and session.amend_requires_force_push():
		_confirm_origin = origin
		_amend_confirm.title = tr("Amend a pushed commit?")
		_amend_confirm.dialog_text = tr("This commit has been pushed. Amending rewrites history and will require a force push.")
		_amend_confirm.ok_button_text = tr("Save amended commit")
		_amend_confirm.cancel_button_text = tr("Cancel")
		_amend_confirm.popup_centered()
		return false
	return _submit_commit(origin)


## Whether the file typed in the diff has unsaved edits and is in the
## commit (ticked in whole or in part).
func _commits_unsaved() -> bool:
	var edited: String = unsaved.path() if unsaved != null else ""
	if edited.is_empty():
		return false
	var index: int = session.change_index(edited)
	var rows: Array[Dictionary] = session.change_rows(index, 1) if index >= 0 else []
	return rows.is_empty() or String(rows[0].get("pick", "none")) != "none"


func _submit_commit(origin: Control = null, skip_hooks: bool = false) -> bool:
	if not can_commit() or (_amending and not session.is_amending()):
		return false
	_output.hide()
	_commit_anyway.hide()
	if skip_hooks:
		_job = session.commit_skipping_hooks(_summary.text, _body.text, _amending)
	else:
		_job = session.commit(_summary.text, _body.text, _amending)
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
	var field: StringName = &"CommitSummaryCounted" if shown else &""
	if _summary.theme_type_variation != field:
		_summary.theme_type_variation = field
	if not shown:
		return
	_summary_count.text = str(length)
	var count: StringName = &"CommitSummaryCountLong" if length > SUMMARY_LONG_FROM else &"CommitSummaryCount"
	if _summary_count.theme_type_variation != count:
		_summary_count.theme_type_variation = count


## The last unpushed commit: a commit or merge icon, its subject and Undo;
## after a rebase made here, the rebase ("Rebased topic onto main").
func _update_undo_strip() -> void:
	var commit_info: Dictionary = session.undoable_commit() if session != null else {}
	_undo_strip.visible = not commit_info.is_empty() and _job < 0
	if commit_info.is_empty():
		return
	var merge: bool = bool(commit_info.get("merge", false))
	var onto: String = String(commit_info.get("rebase_onto", ""))
	var rewrite: String = String(commit_info.get("rewrite", ""))
	_undo_icon.texture = AppTheme.icon(&"GitRebase" if not onto.is_empty() else &"GitMerge" if merge else &"GitCommit")
	var reset: bool = not String(commit_info.get("reset", "")).is_empty()
	var run: String = String(commit_info.get("run", ""))
	if not run.is_empty():
		_undo_icon.texture = AppTheme.icon(&"GitRevert" if run == "revert" else &"GitCherryPick")
		_undo_label.text = (tr("Reverted %d commits") if run == "revert" else tr("Cherry-picked %d commits")) \
				% int(commit_info.get("run_count", 0))
	elif reset:
		_undo_icon.texture = AppTheme.icon(&"GitReset")
		var head: String = session.current_branch()
		_undo_label.text = tr("Reset %s to “%s”") % [head if not head.is_empty() else "HEAD", onto]
	elif rewrite == "absorb":
		_undo_label.text = _absorbed_text(commit_info)
	elif not rewrite.is_empty():
		_undo_label.text = tr(REWRITE_DONE.get(rewrite, "Edited “%s”")) % String(commit_info.get("rewrite_subject", ""))
	elif onto.is_empty():
		_undo_label.text = String(commit_info["subject"])
	else:
		_undo_label.text = tr("Rebased %s onto %s") % [session.current_branch(), onto]
	_undo_label.tooltip_text = _undo_label.text
	_undo_button.tooltip_text = Actions.tooltip(&"commit.undo")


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
		if _amending:
			cancel_amend()
		else:
			set_message(_template[0], _template[1])
		save_draft()
		committed.emit()
	else:
		_show_error(error)
	update_state()


func _on_job_cancelled(job: int, label: String) -> void:
	_on_job_finished(job, label, false, {"title": "Operation cancelled"})


func _show_error(error: Dictionary) -> void:
	var stderr: String = String(error.get("stderr", "")).strip_edges()
	_output.text = stderr if not stderr.is_empty() else tr(String(error.get("title", "Commit failed")))
	_output.show()
	_commit_anyway.visible = String(error.get("kind", "")) == "hook_rejected"


func _apply_theme() -> void:
	_body.custom_minimum_size.y = float(get_theme_constant(&"body_height", THEME_TYPE))
	_output.custom_minimum_size.y = float(get_theme_constant(&"output_height", THEME_TYPE))
	# The count sits in the room the counted field adds inside its right margin.
	var margin: float = get_theme_stylebox(&"normal", &"LineEdit").get_margin(SIDE_RIGHT)
	_summary_count.offset_right = -margin
	_summary_count.offset_left = -margin - float(get_theme_constant(&"count_room", THEME_TYPE))


## "Absorbed 5 changes into 2 commits", or "Absorbed “Fix login” into 2 commits".
func _absorbed_text(commit_info: Dictionary) -> String:
	var commits: int = int(commit_info.get("rewrite_commits", 0))
	var into: String = tr("1 commit") if commits == 1 else tr("%d commits") % commits
	var subject: String = String(commit_info.get("rewrite_subject", ""))
	if not subject.is_empty():
		return tr("Absorbed “%s” into %s") % [subject, into]
	var changes: int = int(commit_info.get("rewrite_changes", 0))
	return tr("Absorbed 1 change into %s") % into if changes == 1 			else tr("Absorbed %d changes into %s") % [changes, into]
