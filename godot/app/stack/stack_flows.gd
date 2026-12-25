class_name StackFlows
extends Node
## Restack's and Push stack's dialogs and what follows them (docs/STACKS.md),
## for one worktree's `RepoOps`:
## - Restack…: the check dialog (a row per branch, bottom up, with the
##   commits it moves, where it stops, the pushed commits it rewrites and the
##   worktree that moves with it; branches leaving the stack; "Runs here"
##   when this worktree switches; blockers named, greying Restack; "Stack is
##   up to date" when nothing moves), then the Restack itself. A conflict
##   selects the worktree its rebase runs in, on the resolver; Continue there
##   carries on (the core starts it) and a second conflict selects the next.
## - Push stack: pushes at once when nothing needs a force push; else a
##   confirmation lists every push (force pushes marked, against the remote
##   branch as last fetched), with a ▾ to push without the force pushes. One
##   toast names what was pushed and skipped.
## The undo strip after a Restack is the stack bar's (`StackBar`).

const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")
## How long the check dialog waits for the check before it opens with a
## spinner, so a fast check opens on its rows.
const OPEN_DELAY: float = 0.2
## Labels of the core's Restack jobs.
const RESTACK_LABEL: String = "restack"
const CONTINUE_LABEL: String = "continue restack"

var ops: RepoOps = null
var feedback: Feedback:
	get:
		return ops.feedback if ops != null else null
var session: RepoSession = null:
	set = set_session

## The Restack check dialog and the Push stack confirmation.
var check_form: FormDialog = null
var push_form: FormDialog = null
## The branch whose stack the dialog checks ("" when none), its check job,
## the check once it arrived and why it failed.
var _branch: String = ""
var _check_job: int = -1
var _check: Dictionary = {}
var _failure: String = ""
## Waiting for the check (or `OPEN_DELAY`) to open the dialog.
var _opening: bool = false
## When the check was asked for, and how long it took to show its rows
## (msec; -1 until then), for timings.
var _asked_msec: int = 0
var rows_msec: int = -1
## Push stack asked for its plan: the branch it was asked for.
var _push_for: String = ""
## The force pushes the confirmation's ▾ left out (named in the toast).
var _left_out: PackedStringArray = PackedStringArray()
## What the check dialog and the push confirmation show, line by line (see
## `dialog_lines` and `push_lines`).
var _lines: PackedStringArray = PackedStringArray()
var _push_lines: PackedStringArray = PackedStringArray()


func _ready() -> void:
	check_form = FORM.instantiate() as FormDialog
	add_child(check_form)
	push_form = FORM.instantiate() as FormDialog
	add_child(push_form)


func set_session(value: RepoSession) -> void:
	if session != null:
		session.restack_check_ready.disconnect(_on_check)
		session.job_finished.disconnect(_on_job_finished)
		session.stack_push_plan_ready.disconnect(_on_push_plan)
	session = value
	if session != null:
		session.restack_check_ready.connect(_on_check)
		session.job_finished.connect(_on_job_finished)
		session.stack_push_plan_ready.connect(_on_push_plan)


# --- Restack ------------------------------------------------------------------

## Checks `branch`'s stack and opens the check dialog once the check arrives
## (or after `OPEN_DELAY`, with a spinner).
func restack(branch: String) -> void:
	_branch = branch
	_check = {}
	_failure = ""
	rows_msec = -1
	_asked_msec = Time.get_ticks_msec()
	_check_job = session.load_restack_check(branch, "stack")
	if _check_job < 0:
		_failure = tr("This stack cannot be checked")
	_opening = true
	if _check_job < 0:
		_show_dialog()
		return
	get_tree().create_timer(OPEN_DELAY).timeout.connect(func() -> void:
		if _opening:
			_show_dialog())


## The check as the dialog shows it (for tests).
func check() -> Dictionary:
	return _check


func _show_dialog() -> void:
	_opening = false
	_render()
	check_form.open()


func _on_check() -> void:
	if _branch.is_empty() or not _check.is_empty() or _check_job < 0:
		return
	var found: Dictionary = session.restack_check()
	if found.is_empty() or String(found.get("branch", "")) != _branch or String(found.get("scope", "")) != "stack":
		return
	_check = found
	rows_msec = Time.get_ticks_msec() - _asked_msec
	if _opening:
		_show_dialog()
	elif check_form.visible:
		_render()
		# The buttons were checked against the spinner's "Checking…".
		check_form.revalidate()
		check_form.fit()


func _render() -> void:
	var c: Dictionary = _check
	_lines = PackedStringArray()
	check_form.get_cancel_button().show()
	if c.is_empty() and _failure.is_empty():
		check_form.begin("Restack", "Restack", Callable())
		check_form.add_control("checking", "", StackRow.new(&"GitBranch", _branch,
				[{"text": tr("Checking…"), "busy": true}]))
		check_form.validator = func(_values: Dictionary) -> String: return tr("Checking…")
		_lines.append(tr("Checking…"))
		check_form.set_ok_icon(AppTheme.icon(&"GitStack"))
		return
	if not _failure.is_empty() or moving_count(c) == 0:
		check_form.begin(tr("Restack onto %s") % String(c.get("onto", "")) if not c.is_empty() else "Restack",
				"Close", Callable())
		var failed: bool = not _failure.is_empty()
		var final: String = _failure if failed else tr("Stack is up to date")
		check_form.add_control("final", "", _line(&"StatusWarning" if failed else &"StatusSuccess",
				final, &"error" if failed else &"success"))
		_lines.append(final)
		check_form.get_cancel_button().hide()
		return
	var conflict: Dictionary = c["conflict"]
	var moving: int = moving_count(c)
	var ok_text: String = tr("Restack and resolve…") if not conflict.is_empty() \
			else tr("Restack 1 branch") if moving == 1 else tr("Restack %d branches") % moving
	check_form.begin(tr("Restack onto %s") % String(c["onto"]), ok_text, func(_values: Dictionary) -> void: apply())
	check_form.set_ok_icon(AppTheme.icon(&"GitStack"))
	for row: StackRow in rows_of(c):
		check_form.add_control("row:" + row.branch_name(), "", row)
		_lines.append("%s: %s" % [row.branch_name(), ", ".join(row.fact_texts())])
	if bool(conflict.get("switches", false)):
		var here: String = tr("Runs here: switches this worktree to %s") % String(conflict["branch"])
		check_form.add_aside(&"GitBranch", here)
		_lines.append(here)
	var blockers: Array = c["blockers"]
	for i: int in blockers.size():
		var text: String = blocker_text(blockers[i] as Dictionary, session)
		check_form.add_control("blocker:%d" % i, "", _line(&"StatusWarning", text, &"warning"))
		_lines.append(text)
	var reason: String = blocker_text(blockers[0] as Dictionary, session) if not blockers.is_empty() else ""
	check_form.validator = func(_values: Dictionary) -> String: return reason


## Restacks `branch`'s stack as the last check found (the merge dialog's
## Move branches above).
func apply_check(branch: String) -> void:
	_branch = branch
	apply()


## Restacks as the last check found; a conflict selects the worktree its
## rebase runs in. A worktree that changed since the check stops it before
## anything moves (the core names it in its error): the dialog checks again.
func apply() -> void:
	ops.when_clear("stack", PackedStringArray([_branch]), _apply)


func _apply() -> void:
	var branch: String = _branch
	var job: int = session.restack()
	if job < 0:
		restack(branch)
		return
	var doing: String = tr("Restacking %s") % branch
	if feedback != null:
		feedback.track(session, job, doing, "", null, func(ok: bool) -> void: _after_restack(job, ok, branch))
	else:
		session.job_finished.connect(func(id: int, _label: String, ok: bool, _error: Dictionary) -> void:
			if id == job:
				_after_restack(job, ok, branch), CONNECT_ONE_SHOT)


func _after_restack(job: int, ok: bool, branch: String) -> void:
	if not ok:
		# Blocked or stale since the check: check again, naming what is in the way.
		restack(branch)
		return
	_follow(session.restacked(job))


## After a Restack or its carry-on here: a pause selects the worktree its
## rebase runs in (this one: the resolver).
func _follow(done: Dictionary) -> void:
	var paused: Dictionary = done.get("paused", {})
	if paused.is_empty():
		return
	ops.show_conflicts_in(String(paused["worktree"]))


func _on_job_finished(_job: int, label: String, ok: bool, _error: Dictionary) -> void:
	# The core carries a paused Restack on after Continue or Skip here.
	if label == CONTINUE_LABEL and ok:
		var last: Dictionary = session.last_restack()
		if not last.is_empty():
			_follow(last)


## Branches that move in check `c` (the conflicting one and those after it
## included).
static func moving_count(c: Dictionary) -> int:
	var n: int = 0
	for row: Dictionary in c.get("rows", []) as Array:
		if String(row["state"]) != "up_to_date":
			n += 1
	return n


## The rows of check `c`: branches leaving the stack (merged), then each
## branch that moves, bottom up; `skip` (unless "") is left out.
static func rows_of(c: Dictionary, skip: String = "") -> Array[StackRow]:
	var out: Array[StackRow] = []
	for merged: String in c.get("merged", PackedStringArray()) as PackedStringArray:
		out.append(StackRow.new(&"GitMerge", merged, [{"text": _t("merged · leaves the stack"),
				"tip": _t("Merged into %s: the branches on it go onto %s") % [String(c["base"]), String(c["onto"])]}],
				true))
	for row: Dictionary in c.get("rows", []) as Array:
		var branch: String = String(row["branch"])
		if String(row["state"]) == "up_to_date" or branch == skip:
			continue
		out.append(StackRow.new(&"GitBranch", branch, row_facts(row)))
	return out


## The facts of a check row: the commits it moves, where it stops, the
## pushed commits it rewrites, commits dropped, its new base when its parent
## left, and the worktree that moves with it.
static func row_facts(row: Dictionary) -> Array[Dictionary]:
	var facts: Array[Dictionary] = []
	var commits: int = int(row["commits"])
	match String(row["state"]):
		"conflict":
			var stop: Dictionary = row["stop"]
			var at: String = _t("Stops at %s “%s”") % [ShortHash.of(String(stop["oid"])), String(stop["subject"])]
			facts.append({"text": at, "tone": &"error",
					"tip": _t("Its rebase stops on conflicts here: you resolve them, then Continue")})
		"waits":
			facts.append({"text": _t("after the conflict"),
					"tip": _t("Checked again once %s is rebased") % String(row["waits_for"])})
		_:
			facts.append({"text": _t("1 commit") if commits == 1 else _t("%d commits") % commits})
	var pushed: int = int(row["pushed"])
	if pushed > 0:
		facts.append({"text": _t("1 pushed") if pushed == 1 else _t("%d pushed") % pushed, "tone": &"warning",
				"tip": _t("Rewrites pushed commits: Push stack force-pushes them")})
	var dropped: int = int(row["dropped"])
	if dropped > 0:
		facts.append({"text": _t("1 dropped") if dropped == 1 else _t("%d dropped") % dropped,
				"tip": _t("Their changes are already there")})
	var left: String = String(row["leaves_parent"])
	if not left.is_empty():
		facts.append({"text": _t("onto %s") % String(row["onto"]),
				"tip": _t("%s was merged: it goes onto %s") % [left, String(row["onto"])]})
	var worktree: String = String(row["worktree"])
	if not worktree.is_empty():
		facts.append({"text": worktree.trim_suffix("/").get_file(), "icon": &"Folder",
				"tip": _t("Checked out in %s: it moves there too") % worktree})
	return facts


## A blocker of a check (`RepoSession.restack_check`) as a line: "login has
## local changes", "login: rebasing", "Restack paused at feat-b".
static func blocker_text(b: Dictionary, from: RepoSession = null) -> String:
	var where: String = String(b["worktree"]).trim_suffix("/").get_file()
	match String(b["reason"]):
		"local_changes":
			return _t("%s has local changes") % where
		"operation":
			var op: String = String(b["operation"])
			return _t("%s: %s") % [where, _t(String(RepoOps.OPERATION_FACTS.get(op, op)))]
		"paused":
			var paused: Dictionary = from.restack_paused() if from != null else {}
			return _t("Restack paused at %s") % String(paused["branch"]) if not paused.is_empty() \
					else _t("A Restack is paused")
	return _t("%s: %s") % [where, String(b["text"])]


## An icon and a label tinted by `tone` (`success`, `warning`, `error`).
func _line(icon: StringName, text: String, tone: StringName) -> HBoxContainer:
	var row: HBoxContainer = HBoxContainer.new()
	var rect: TextureRect = TextureRect.new()
	var side: float = float(check_form.get_theme_constant(&"icon_size", FormDialog.THEME_TYPE))
	rect.texture = AppTheme.tintable_icon(icon)
	rect.custom_minimum_size = Vector2(side, side)
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	rect.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var color: Color = check_form.get_theme_color(StringName(String(tone) + "_color"), &"SummaryBadge")
	rect.modulate = color
	row.add_child(rect)
	var label: Label = Label.new()
	label.text = text
	label.add_theme_color_override(&"font_color", color)
	# Trimmed, not wrapped: a wrapping label measures one word per line
	# while the dialog fits itself, leaving it far too tall.
	label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	label.tooltip_text = text
	label.mouse_filter = Control.MOUSE_FILTER_PASS
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(label)
	return row


## The dialog's lines in order: each row's branch with its facts, the
## asides and the blockers, or the final line (for tests and screenshots).
func dialog_lines() -> PackedStringArray:
	return _lines


# --- Push stack ---------------------------------------------------------------

## Plans what each branch of `branch`'s stack needs, then pushes, asking
## first when a force push is among them.
func push_stack(branch: String) -> void:
	_push_for = branch
	if session.load_stack_push_plan(branch) < 0:
		_push_for = ""


func _on_push_plan() -> void:
	if _push_for.is_empty():
		return
	_push_for = ""
	var plan: Dictionary = session.stack_push_plan()
	var items: Array = plan.get("items", [])
	if items.is_empty():
		_toast(tr("Nothing to push"), _skipped_text(plan.get("skipped", []) as Array))
		return
	if not bool(plan.get("needs_confirmation", false)):
		_push(false, items.size())
		return
	_open_push(plan)


func _open_push(plan: Dictionary) -> void:
	var items: Array = plan["items"]
	var force: PackedStringArray = plan["force"]
	var others: int = items.size() - force.size()
	var count_text: String = tr("Push 1 branch") if items.size() == 1 else tr("Push %d branches") % items.size()
	push_form.begin("Push stack", count_text, func(_values: Dictionary) -> void: _push(false, items.size()))
	push_form.set_ok_icon(AppTheme.icon(&"GitPush"))
	# Pushes of one stack go to one remote, as a rule.
	var age: String = _fetch_age(String((items[0] as Dictionary)["remote"]))
	_push_lines = PackedStringArray()
	for item: Dictionary in items:
		var fact: Dictionary = _push_fact(item, _fetch_age(String(item["remote"])))
		push_form.add_control("push:" + String(item["branch"]), "", StackRow.new(&"GitBranch",
				String(item["branch"]), [fact]))
		_push_lines.append("%s: %s (%s)" % [String(item["branch"]), String(fact["text"]), String(fact["tip"])])
	for skip: Dictionary in plan.get("skipped", []) as Array:
		if String(skip["reason"]) in ["up_to_date", "merged"]:
			continue
		push_form.add_control("skip:" + String(skip["branch"]), "", StackRow.new(&"GitBranch",
				String(skip["branch"]), [{"text": _skip_reason(skip)}], true))
		_push_lines.append("%s: %s" % [String(skip["branch"]), _skip_reason(skip)])
	var aside: String = tr("Force pushes replace the remote branches as last fetched, %s") % age 			if not age.is_empty() else tr("Force pushes replace the remote branches as last fetched")
	push_form.add_aside(&"StatusWarning", aside)
	_push_lines.append(aside)
	var without: String = tr("Push 1 branch") if others == 1 else tr("Push %d branches") % others
	push_form.set_menu([{"label": "Push without force pushes", "icon": &"GitPush", "disabled": others == 0,
			"tooltip": "Nothing else to push" if others == 0 else without,
			"run": func(_values: Dictionary) -> void:
				_push(true, others)
				_left_out = force}])
	push_form.open()


## The push confirmation's lines: each push with its fact and tooltip, the
## branches left out, the aside (for tests and screenshots).
func push_lines() -> PackedStringArray:
	return _push_lines


## How long ago `remote` was fetched ("5 min ago"), or "" when that is not
## known (the leases are then as the last fetch left them, of unknown age).
func _fetch_age(remote: String) -> String:
	var seconds: int = session.seconds_since_fetch(remote)
	return RepoOps.ago(seconds) if seconds >= 0 else ""


func _push_fact(item: Dictionary, age: String) -> Dictionary:
	var commits: int = int(item["commits"])
	var remote_branch: String = "%s/%s" % [String(item["remote"]), String(item["remote_branch"])]
	match String(item["action"]):
		"force":
			return {"text": tr("Force push · %d") % commits, "tone": &"warning",
					"tip": tr("Replaces %s as last fetched (%s)") % [remote_branch, age] if not age.is_empty()
						else tr("Replaces %s as last fetched") % remote_branch}
		"publish":
			return {"text": tr("Publish"), "icon": &"GitPush", "tip": tr("Creates %s") % remote_branch}
	return {"text": tr("Push · %d") % commits, "tip": tr("Adds to %s") % remote_branch}


## Pushes the last plan (`skip_force`: without its force pushes); one toast
## names what was pushed and skipped.
func _push(skip_force: bool, count: int) -> void:
	_left_out = PackedStringArray()
	var job: int = session.push_stack(skip_force)
	if job < 0:
		return
	var doing: String = tr("Pushing 1 branch") if count == 1 else tr("Pushing %d branches") % count
	if feedback != null:
		feedback.track(session, job, doing, "", null, func(ok: bool) -> void:
			if ok:
				_pushed(job))


func _pushed(job: int) -> void:
	var done: Dictionary = session.stack_pushed(job)
	var names: PackedStringArray = PackedStringArray()
	for item: Dictionary in done.get("pushed", []) as Array:
		names.append(String(item["branch"]))
	var parts: PackedStringArray = PackedStringArray()
	var skipped_text: String = _skipped_text(done.get("skipped", []) as Array)
	if not skipped_text.is_empty():
		parts.append(skipped_text)
	for branch: String in _left_out:
		parts.append(tr("%s not force-pushed") % branch)
	var skipped: String = "  ·  ".join(parts)
	if names.is_empty():
		_toast(tr("Nothing pushed"), skipped)
		return
	var text: String = tr("Pushed %s") % ", ".join(names)
	if not skipped.is_empty():
		text += "  ·  " + skipped
	if feedback != null and feedback.toasts != null:
		feedback.toasts.show_success(text)


## "c skipped: rebasing", one per branch left out (up to date and merged ones
## need no word).
func _skipped_text(skipped: Array) -> String:
	var parts: PackedStringArray = PackedStringArray()
	for skip: Dictionary in skipped:
		if String(skip["reason"]) in ["up_to_date", "merged"]:
			continue
		parts.append(tr("%s skipped: %s") % [String(skip["branch"]), _skip_reason(skip)])
	return "  ·  ".join(parts)


func _skip_reason(skip: Dictionary) -> String:
	match String(skip["reason"]):
		"behind":
			return tr("behind, pull first")
		"diverged":
			return tr("diverged, pull first")
		"operation":
			var op: String = String(skip["operation"])
			return tr(String(RepoOps.OPERATION_FACTS.get(op, op)))
		"no_remote":
			return tr("no remote")
		"merged":
			return tr("merged")
	return tr("up to date")


func _toast(title: String, message: String) -> void:
	if feedback != null and feedback.toasts != null:
		feedback.toasts.show_toast(title, message)


static func _t(text: String) -> String:
	return String(TranslationServer.translate(text))
