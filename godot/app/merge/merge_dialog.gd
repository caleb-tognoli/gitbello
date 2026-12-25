class_name MergeDialog
extends ConfirmationDialog
## Merging a branch, remote branch, tag or commit into the current branch,
## or rebasing the current branch onto it (UX.md Merge with preview); or,
## opened with `open_pick`, cherry-picking commits onto it, in the same rows:
## `commits → here` (a plain chip), the badges, Commit | Leave in Changes in
## the strategy's place, Conflicts and Commits (those the branch already has
## dimmed and left out); or, opened with `open_land`, landing a worktree:
## `its branch → target ▾` (the target chip picks another local branch), no
## Rebase, and Then delete with Clean up's chips (`CleanupChip`: the folder,
## the branch, its pushed copy) while the merge would finish at once.
## Rows: `source ▾ → here` (the source chip picks another branch and checks
## again), badges with what the preview found, the strategy (Merge | Squash
## | Fast-forward | Rebase), the merge commit's message, then Conflicts and
## Commits (a rebase: To replay, then Incoming), which fold and scroll after
## a few rows. The primary button says what will happen. Nothing to merge or
## a failed preview leaves the chips, one line and Close. Rebase checks its
## commits one by one when it is picked. Compare, at the footer's left,
## closes the dialog to read the merge's two sides in Compare, whose
## Merge… opens it again with the strategy that was picked. Each strategy's
## segment has a hover card with what it makes of the history (a
## `MergeSketch` of this merge's branches and counts); a greyed one keeps its
## reason.

## Cherry-pick `oids` (oldest first) onto the current branch, shown as
## `shown`; `no_commit` leaves the result in Changes, `shelve` puts the local
## changes the picks touch on a shelf first.
signal pick_requested(oids: PackedStringArray, shown: String, no_commit: bool, shelve: bool)
## Run `strategy` (`merge`, `squash`, `ff`, `rebase`) on `target` (shown as
## `shown`) with `message` (merge only); `shelve` puts local changes on a
## shelf first (those the merge touches; a rebase needs all of them away).
signal start_requested(target: String, shown: String, strategy: String, message: String, shelve: bool)
## Compare was pressed: show the current branch beside `target` in Compare.
signal compare_requested(target: String)
## Rebase with Move branches above on: Restack the current branch's stack as
## the box's check found (docs/STACKS.md).
signal restack_requested()
## Land: merge worktree `land`'s (`RepoSession.land_info`) branch into local
## branch `target` with `strategy` (`merge`, `squash`, `ff`), then delete
## `parts` (`folder`, `branch`, `remote`); see `start_requested` for the rest.
signal land_requested(land: Dictionary, target: String, strategy: String, message: String, shelve: bool,
		parts: PackedStringArray)

## A strategy segment whose hover card `make` builds (null: its plain
## tooltip, the reason a greyed one has).
class StrategyButton extends Button:
	var make: Callable

	func _make_custom_tooltip(_for_text: String) -> Object:
		return make.call() if make.is_valid() else null


const THEME_TYPE: StringName = &"MergeDialog"
const BADGE: StringName = &"SummaryBadge"
## The picker's segments in order: `[id, label, icon]`.
const STRATEGIES: Array[Array] = [
	["merge", "Merge", &"GitMerge"],
	["squash", "Squash", &"GitSquash"],
	["ff", "Fast-forward", &"GitFastForward"],
	["rebase", "Rebase", &"GitRebase"],
]
## The picker's segments when cherry-picking: `[id, label, icon]`.
const PICK_STRATEGIES: Array[Array] = [
	["pick", "Commit", &"GitCommit"],
	["changes", "Leave in Changes", &"FileList"],
]
## The primary button when local changes go on a shelf first.
const SHELVE_FIRST: Dictionary[String, String] = {
	"merge": "Shelve changes and merge",
	"squash": "Shelve changes and squash",
	"ff": "Shelve changes and fast-forward",
	"rebase": "Shelve changes and rebase",
	"pick": "Shelve changes and cherry-pick",
	"land": "Shelve changes and land",
}

var session: RepoSession = null:
	set(value):
		if session != null:
			session.merge_preview_ready.disconnect(_on_preview)
			session.rebase_check_ready.disconnect(_on_rebase_check)
			session.restack_check_ready.disconnect(_on_stack_check)
			session.pick_check_ready.disconnect(_on_pick_check)
			session.job_finished.disconnect(_on_job_finished)
		session = value
		_popover.session = value
		if session != null:
			session.merge_preview_ready.connect(_on_preview)
			session.rebase_check_ready.connect(_on_rebase_check)
			session.restack_check_ready.connect(_on_stack_check)
			session.pick_check_ready.connect(_on_pick_check)
			session.job_finished.connect(_on_job_finished)

## What is merged: a full ref name or a commit, and how it is shown.
var _target: String = ""
var _shown: String = ""
var _preview_job: int = -1
## The preview once it arrived (`RepoSession.merge_preview`), else empty.
var _preview: Dictionary = {}
## Why the preview failed, or "".
var _failure: String = ""
var _strategy: String = "merge"
## What Compare left: `{target, strategy}`; opening `target` again picks
## that strategy once the preview allows it.
var _compared: Dictionary = {}
## The strategy to pick once the preview arrives, or "".
var _wanted: String = ""
var _compare_button: Button = null
## The rebase check (`RepoSession.rebase_check`) once it arrived, its job
## (-1 until Rebase is picked), and why it failed.
var _rebase: Dictionary = {}
var _rebase_job: int = -1
var _rebase_failure: String = ""

var _box: VBoxContainer = VBoxContainer.new()
var _source_button: Button = Button.new()
var _source_row: HBoxContainer = HBoxContainer.new()
var _source_icon: TextureRect = TextureRect.new()
var _source_label: Label = Label.new()
var _here_label: Label = Label.new()
## The first row, wrapping when it runs out of width: `source ▾ →`, the
## current branch, then the badges (or the spinner while checking).
var _head: HFlowContainer = HFlowContainer.new()
var _from: HBoxContainer = HBoxContainer.new()
var _to: PanelContainer = PanelContainer.new()
var _popover: BranchPopover = BranchPopover.new()
## The badges in `_head`, after the branches.
var _badges: Array[Control] = []
var _checking: HBoxContainer = HBoxContainer.new()
var _spinner: TextureRect = null
var _spin: Tween = null
var _final: HBoxContainer = HBoxContainer.new()
var _final_icon: TextureRect = null
var _final_label: Label = Label.new()
## The line of a final state ("main already has everything in topic").
## A dim line under the first row ("Checked the first 100").
var _note: Label = Label.new()
var _picker: PanelContainer = PanelContainer.new()
var _segments: Dictionary[String, Button] = {}
var _message: TextEdit = TextEdit.new()
var _conflicts: MergeSection = MergeSection.new()
var _commits: MergeSection = MergeSection.new()
## A rebase's incoming commits (`_commits` lists what it replays).
var _incoming: MergeSection = MergeSection.new()
## Rebasing the bottom branch of a stack onto its base: Move branches above
## (N), on by default, with the branches it also moves as rows (the Restack
## check's), and that check once it arrived (its job, -1 until asked).
var _stack_box: CheckBox = CheckBox.new()
var _stack_rows: VBoxContainer = VBoxContainer.new()
var _stack_check: Dictionary = {}
var _stack_job: int = -1
## Cherry-picking: the commits asked for (empty when merging), the check
## (`RepoSession.pick_check`) once it arrived, its job and why it failed.
var _picks: PackedStringArray = PackedStringArray()
var _pick: Dictionary = {}
var _pick_job: int = -1
var _pick_failure: String = ""
## The commits' chip, in the source chip's place while cherry-picking.
var _pick_chip: PanelContainer = PanelContainer.new()
var _pick_label: Label = Label.new()
## The commits listed as already on the branch, as short hashes.
var _applied: PackedStringArray = PackedStringArray()
## Landing: what it starts from (`RepoSession.land_info`, empty otherwise),
## the branch it lands on, and what goes after the merge, by part.
var _land: Dictionary = {}
var _land_target: String = ""
var _parts: Dictionary[String, bool] = {"folder": false, "branch": false, "remote": false}
var _pick_icon: TextureRect = null
## The target's chip, in the current branch's place while landing.
var _target_button: Button = Button.new()
var _target_row: HBoxContainer = HBoxContainer.new()
var _target_label: Label = Label.new()
## Then delete and its chips, by part.
var _delete_row: HBoxContainer = HBoxContainer.new()
var _delete_label: Label = Label.new()
var _delete_chips: HFlowContainer = HFlowContainer.new()
var _chips: Dictionary[String, CleanupChip] = {}


func _ready() -> void:
	get_ok_button().theme_type_variation = &"PrimaryButton"
	FormDialog.align_right(self, get_ok_button())
	# Compare at the footer's left, before the spacer that pushes the
	# others right.
	_compare_button = Button.new()
	_compare_button.text = tr("Compare")
	_compare_button.pressed.connect(_compare)
	var footer: HBoxContainer = get_ok_button().get_parent() as HBoxContainer
	footer.add_child(_compare_button)
	footer.move_child(_compare_button, 0)
	confirmed.connect(_start)
	add_child(_box)
	# Row 1: source ▾ → here, then the badges, wrapping as needed.
	var chips: HBoxContainer = _from
	_source_button.theme_type_variation = &"RefChipButton"
	_source_button.tooltip_text = tr("Pick another branch")
	_source_button.pressed.connect(func() -> void: _popover.open_below(_source_button, true))
	_fill_chip_button(_source_button, _source_row, _source_icon, _source_label)
	chips.add_child(_source_button)
	_pick_chip.theme_type_variation = &"RefChip"
	_pick_chip.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var pick_row: HBoxContainer = HBoxContainer.new()
	_pick_icon = _icon_rect(&"GitCommit")
	pick_row.add_child(_pick_icon)
	pick_row.add_child(_pick_label)
	_pick_chip.add_child(pick_row)
	_pick_chip.hide()
	chips.add_child(_pick_chip)
	var arrow: Label = Label.new()
	arrow.text = "→"
	arrow.theme_type_variation = &"DimLabel"
	chips.add_child(arrow)
	_head.add_child(chips)
	_to.theme_type_variation = &"RefChip"
	_to.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var here_row: HBoxContainer = HBoxContainer.new()
	here_row.add_child(_icon_rect(&"GitBranch"))
	here_row.add_child(_here_label)
	_to.add_child(here_row)
	_head.add_child(_to)
	_target_button.theme_type_variation = &"RefChipButton"
	_target_button.tooltip_text = tr("Pick another branch")
	_target_button.pressed.connect(func() -> void:
		_popover.open_to_land(_target_button, String(_land["branch"]), _land_target))
	_fill_chip_button(_target_button, _target_row, _icon_rect(&"GitBranch"), _target_label)
	_target_button.hide()
	_head.add_child(_target_button)
	_box.add_child(_head)
	# Checking (in the first row), or the final line under it.
	_checking.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_spinner = _icon_rect(&"Reload")
	_spinner.modulate.a = 0.6
	_checking.add_child(_spinner)
	var checking: Label = Label.new()
	checking.text = tr("Checking…")
	checking.theme_type_variation = &"DimLabel"
	_checking.add_child(checking)
	_head.add_child(_checking)
	_final_icon = _icon_rect(&"StatusSuccess")
	_final.add_child(_final_icon)
	_final_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_final_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_final.add_child(_final_label)
	_box.add_child(_final)
	_note.theme_type_variation = &"DimLabel"
	_box.add_child(_note)
	# Row 3: the strategy.
	_picker.theme_type_variation = &"ViewTabs"
	_picker.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	var switch: HBoxContainer = HBoxContainer.new()
	switch.theme_type_variation = &"ViewSwitch"
	var group: ButtonGroup = ButtonGroup.new()
	for entry: Array in STRATEGIES + PICK_STRATEGIES:
		var id: String = entry[0]
		var button: StrategyButton = StrategyButton.new()
		button.make = func() -> TooltipCard: return strategy_card(id)
		button.theme_type_variation = &"ViewTab"
		button.toggle_mode = true
		button.button_group = group
		button.text = tr(String(entry[1]))
		button.icon = AppTheme.icon(entry[2])
		button.pressed.connect(func() -> void: set_strategy(id))
		switch.add_child(button)
		_segments[id] = button
	_picker.add_child(switch)
	_box.add_child(_picker)
	_stack_box.button_pressed = true
	_stack_box.toggled.connect(func(_on: bool) -> void: _render())
	_box.add_child(_stack_box)
	_box.add_child(_stack_rows)
	# One line until the message has more: the box grows with its text.
	_message.placeholder_text = tr("Merge commit message")
	_message.scroll_fit_content_height = true
	_message.wrap_mode = TextEdit.LINE_WRAPPING_BOUNDARY
	_message.text_changed.connect(_fit_later)
	_box.add_child(_message)
	_conflicts.folded_changed.connect(_fit_later)
	_box.add_child(_conflicts)
	_commits.folded_changed.connect(_fit_later)
	_box.add_child(_commits)
	_incoming.folded_changed.connect(_fit_later)
	_box.add_child(_incoming)
	_delete_label.text = tr("Then delete")
	_delete_label.theme_type_variation = &"DimLabel"
	_delete_label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_delete_row.add_child(_delete_label)
	_delete_chips.theme_type_variation = &"CleanupChipFlow"
	_delete_chips.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	for part: String in _parts:
		var chip: CleanupChip = CleanupChip.new()
		chip.focus_mode = Control.FOCUS_ALL
		chip.focus_entered.connect(func() -> void: chip.marked = true)
		chip.focus_exited.connect(func() -> void: chip.marked = false)
		chip.pressed.connect(func() -> void: set_part(part, not _parts[part]))
		_delete_chips.add_child(chip)
		_chips[part] = chip
	_delete_row.add_child(_delete_chips)
	_delete_row.hide()
	_box.add_child(_delete_row)
	_popover.merge_chosen.connect(func(ref: Dictionary) -> void: _load(String(ref["name"]), String(ref["short"])))
	_popover.land_chosen.connect(func(ref: Dictionary) -> void: set_land_target(String(ref["short"])))
	add_child(_popover)
	_apply_theme()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_apply_theme()
	elif what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		for entry: Array in STRATEGIES + PICK_STRATEGIES:
			_segments[String(entry[0])].text = tr(String(entry[1]))
		_compare_button.text = tr("Compare")
		_delete_label.text = tr("Then delete")
		if visible:
			_render()


## Opens the dialog for `target` (a branch, remote branch or tag by full
## name, or a commit), shown as `shown`; it fills in once the preview arrives.
func open(target: String, shown: String = "") -> void:
	_picks = PackedStringArray()
	_land = {}
	_strategy = "merge"
	_wanted = String(_compared.get("strategy", "")) if String(_compared.get("target", "")) == target else ""
	_compared = {}
	_load(target, shown)
	popup_centered(Vector2i(get_theme_constant(&"width", THEME_TYPE), 0))
	_fit_later()


## Opens the dialog to cherry-pick `oids` (oldest first) onto the current
## branch, shown as `shown` (one commit's subject, or "3 commits"); it fills
## in once the check arrives.
func open_pick(oids: PackedStringArray, shown: String) -> void:
	_picks = oids
	_land = {}
	_target = ""
	_shown = shown
	_compared = {}
	_wanted = ""
	_strategy = "pick"
	_pick = {}
	_pick_failure = ""
	_commits.touched = false
	_conflicts.touched = false
	_pick_job = session.load_pick_check(oids) if session != null else -1
	if _pick_job < 0:
		_pick_failure = tr("These commits cannot be cherry-picked")
	_render()
	popup_centered(Vector2i(get_theme_constant(&"width", THEME_TYPE), 0))
	_fit_later()


## Opens the dialog to land a worktree (`land`: `RepoSession.land_info`) on
## the branch it names; it fills in once the preview arrives.
func open_land(land: Dictionary) -> void:
	_picks = PackedStringArray()
	_land = land
	_compared = {}
	_wanted = ""
	# What would leave something behind to look at stays, unless asked for.
	var clear: bool = int(land["changed"]) == 0 and int(land["stacked"]) == 0 and not bool(land["locked"])
	_parts = {"folder": clear, "branch": clear, "remote": false}
	set_land_target(String(land["target"]))
	popup_centered(Vector2i(get_theme_constant(&"width", THEME_TYPE), 0))
	_fit_later()


## Whether the dialog lands a worktree (opened with `open_land`).
func is_landing() -> bool:
	return not _land.is_empty()


## Lands on local branch `target` instead, and checks again.
func set_land_target(target: String) -> void:
	_land_target = target
	_strategy = "merge"
	_load("refs/heads/" + String(_land["branch"]), String(_land["branch"]))


func land_target() -> String:
	return _land_target


## Turns part `part` (`folder`, `branch`, `remote`) of Then delete on or
## off. git deletes no branch that is checked out: the branch goes only with
## the folder.
func set_part(part: String, on: bool) -> void:
	_parts[part] = on
	if part == "folder" and not on:
		_parts["branch"] = false
	elif part == "branch" and on:
		_parts["folder"] = true
	_render()


## The parts that go after the merge, in order; none while the merge stops
## first (conflicts, or a squash to commit).
func land_parts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	if not _land_stops():
		for part: String in _parts:
			if _parts[part] and _has_part(part):
				out.append(part)
	return out


## Then delete's chips as text (for tests and screenshots).
func part_texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	if _delete_row.visible:
		for part: String in _chips:
			if _chips[part].visible:
				out.append(_chips[part].text())
	return out


func part_chip(part: String) -> CleanupChip:
	return _chips[part]


func target_button() -> Button:
	return _target_button


## Whether the dialog cherry-picks (opened with `open_pick`).
func is_picking() -> bool:
	return not _picks.is_empty()


## The cherry-pick check as it arrived (for RepoOps: the commits' messages).
func pick_check() -> Dictionary:
	return _pick


## The commits listed as already on the branch, as short hashes (for tests).
func applied_rows() -> PackedStringArray:
	return _applied.duplicate() if _commits.visible else PackedStringArray()


func pick_chip() -> PanelContainer:
	return _pick_chip


## Checks `target` again from the start (opening, or the source chip).
func _load(target: String, shown: String) -> void:
	_target = target
	_shown = shown if not shown.is_empty() else (ShortHash.of(target) if target.is_valid_hex_number() else target)
	_preview = {}
	_failure = ""
	_message.text = ""
	_commits.touched = false
	_incoming.touched = false
	_rebase = {}
	_rebase_job = -1
	_rebase_failure = ""
	_stack_check = {}
	_stack_job = -1
	_stack_box.set_pressed_no_signal(true)
	if session == null:
		_preview_job = -1
	elif is_landing():
		_preview_job = session.load_land_preview(String(_land["path"]), _land_target)
	else:
		_preview_job = session.load_merge_preview(target)
	if _preview_job < 0:
		_failure = tr("This cannot be merged")
	_render()


## The strategy the picker shows (`merge`, `squash`, `ff`, `rebase`).
func strategy() -> String:
	return _strategy


## Picks `id` if it can run now. Returns whether it did.
func set_strategy(id: String) -> bool:
	if not _segments.has(id) or _segments[id].disabled:
		return false
	_strategy = id
	if id == "rebase" and _rebase_job < 0 and _rebase.is_empty():
		_rebase_job = session.load_rebase_check(_target)
		if _rebase_job < 0:
			_rebase_failure = tr("This cannot be rebased")
	if id == "rebase" and _stack_job < 0 and _stack_above() > 0:
		_stack_job = session.load_restack_check(session.current_branch(), "stack")
	_render()
	return true


## Whether segment `id` can be picked, and why not (for tests).
func strategy_enabled(id: String) -> bool:
	return _segments.has(id) and not _segments[id].disabled


func strategy_reason(id: String) -> String:
	return _segments[id].tooltip_text if _segments.has(id) else ""


## Strategy `id`'s segment (for visual scripts: where its card shows).
func strategy_button(id: String) -> Button:
	return _segments.get(id, null)


## The badges' texts in order, or the checking or final line (for tests).
func summary_texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	if _checking.visible:
		out.append(tr("Checking…"))
	elif _final.visible:
		out.append(_final_label.text)
	else:
		for badge: Control in _badges:
			out.append(String(badge.get_meta(&"text", "")))
	return out


## The conflicted files listed (for tests).
func conflict_paths() -> PackedStringArray:
	return _conflicts.row_keys() if _conflicts.visible else PackedStringArray()


## The commits listed, as short hashes (for tests).
func commit_rows() -> PackedStringArray:
	return _commits.row_keys() if _commits.visible else PackedStringArray()


## The dim line under the badges, or "" (for tests).
func note_text() -> String:
	return _note.text if _note.visible else ""


func incoming_section() -> MergeSection:
	return _incoming


func conflicts_section() -> MergeSection:
	return _conflicts


func commits_section() -> MergeSection:
	return _commits


func source_button() -> Button:
	return _source_button


func source_text() -> String:
	return _source_label.text


func branch_popover() -> BranchPopover:
	return _popover


func message_edit() -> TextEdit:
	return _message


## The branch merged into: the current one, or the one landed on.
func _here() -> String:
	if is_landing():
		return _land_target
	var branch: String = session.current_branch() if session != null else ""
	return branch if not branch.is_empty() else tr("this commit")


func _on_preview(target: String) -> void:
	if not visible or target != _target or not _preview.is_empty():
		return
	var found: Dictionary = session.merge_preview()
	if String(found.get("into", "")) != (_land_target if is_landing() else ""):
		return
	_preview = found
	_message.text = String(_preview.get("message", ""))
	_strategy = "ff" if bool(_preview.get("can_ff", false)) else "merge"
	_render()
	if not _wanted.is_empty():
		set_strategy(_wanted)
		_wanted = ""
	get_ok_button().grab_focus()


func _on_pick_check() -> void:
	if not visible or _picks.is_empty() or not _pick.is_empty():
		return
	var found: Dictionary = session.pick_check()
	if found.get("commits", PackedStringArray()) != _picks:
		return
	_pick = found
	_render()
	get_ok_button().grab_focus()


func _on_rebase_check(target: String) -> void:
	if not visible or target != _target or not _rebase.is_empty():
		return
	_rebase = session.rebase_check()
	_render()


func _on_job_finished(job: int, _label: String, ok: bool, error: Dictionary) -> void:
	if ok or job < 0 or not visible:
		return
	if job == _preview_job:
		_failure = String(error.get("message", ""))
		if _failure.is_empty():
			_failure = tr("This cannot be merged")
		_render()
	elif job == _pick_job and not _picks.is_empty():
		_pick_failure = String(error.get("message", ""))
		if _pick_failure.is_empty():
			_pick_failure = tr("These commits cannot be cherry-picked")
		_render()
	elif job == _rebase_job:
		_rebase_failure = String(error.get("message", ""))
		if _rebase_failure.is_empty():
			_rebase_failure = tr("This cannot be rebased")
		_render()


## Lays the dialog out for the preview and the strategy.
func _render() -> void:
	_render_rows()
	# Enabled segments show their card once there is something to draw.
	var known: bool = not _pick.is_empty() if is_picking() else not _preview.is_empty()
	for id: String in _segments:
		var button: Button = _segments[id]
		if known and button.visible and not button.disabled:
			button.tooltip_text = _card_title(id)


## The hover card of strategy `id`'s segment, or null while it is greyed or
## nothing is known yet.
func strategy_card(id: String) -> TooltipCard:
	if not _segments.has(id) or _segments[id].disabled or not _segments[id].visible:
		return null
	var own: int = 0
	var incoming: int = 0
	var source: String = _shown
	if is_picking():
		if _pick.is_empty():
			return null
		incoming = _pick_count()
		source = ""
	else:
		if _preview.is_empty():
			return null
		own = int(_preview.get("own_count", 0)) + int(_preview.get("own_merges", 0))
		incoming = int(_preview.get("commit_count", 0))
	var card: TooltipCard = TooltipCard.new().title(_card_title(id)).fact(_card_fact(id))
	card.add_child(MergeSketch.new().show_strategy(id, _here(), source, own, incoming))
	return card


## How many commits the cherry-pick check found to pick.
func _pick_count() -> int:
	var to_pick: PackedStringArray = _pick.get("to_pick", PackedStringArray())
	return to_pick.size()


## A strategy card's title: what the strategy does, as its button says it.
func _card_title(id: String) -> String:
	var into: String = MergeSketch.short_name(_here())
	var picks: int = _pick_count()
	match id:
		"merge":
			return tr("Create merge commit")
		"squash":
			return tr("Squash %s") % _commits_text(int(_preview.get("commit_count", 0)))
		"ff":
			return tr("Fast-forward %s") % into
		"rebase":
			return tr("Rebase %s") % into
		"pick":
			return tr("Cherry-pick") if picks == 1 else tr("Cherry-pick %d commits") % picks
		"changes":
			return tr("Bring into Changes") if picks == 1 else tr("Bring %d commits into Changes") % picks
	return ""


## A strategy card's line under the title: what happens to the history.
func _card_fact(id: String) -> String:
	var into: String = MergeSketch.short_name(_here())
	var picks: int = _pick_count()
	var source: String = MergeSketch.short_name(_shown)
	match id:
		"merge":
			return tr("A merge commit joins %s into %s") % [source, into]
		"squash":
			return tr("%s's changes become one new commit on %s") % [source, into]
		"ff":
			return tr("%s moves to %s") % [into, source]
		"rebase":
			return tr("%s's commits are replayed on %s") % [into, source]
		"pick":
			return tr("Copied onto %s as a new commit") % into if picks == 1 \
					else tr("Copied onto %s as new commits") % into
		"changes":
			return tr("The changes are left uncommitted on %s") % into
	return ""


func _render_rows() -> void:
	var picking: bool = not _picks.is_empty()
	var landing: bool = is_landing()
	_source_button.visible = not picking and not landing
	_pick_chip.visible = picking or landing
	_pick_icon.texture = AppTheme.icon(&"GitBranch" if landing else &"GitCommit")
	_to.visible = not landing
	_target_button.visible = landing
	_delete_row.visible = false
	for entry: Array in STRATEGIES:
		_segments[String(entry[0])].visible = not picking and not (landing and String(entry[0]) == "rebase")
	for entry: Array in PICK_STRATEGIES:
		_segments[String(entry[0])].visible = picking
	if picking:
		_render_pick()
		return
	var into: String = _here()
	var rebasing: bool = _strategy == "rebase"
	title = tr("Rebase %s") % into if rebasing else tr("Merge into %s") % into
	_set_route_tooltip(tr("%s's commits are replayed on %s") % [into, _shown] if rebasing else "")
	_source_label.text = _shown
	_source_icon.texture = AppTheme.icon(_ref_icon(_target))
	_here_label.text = into
	if landing:
		title = tr("Land %s") % _shown
		_pick_label.text = _shown
		_pick_chip.tooltip_text = String(_land["path"])
		_target_label.text = into
	var ok: Button = get_ok_button()
	ok.visible = true
	cancel_button_text = tr("Cancel")
	_compare_button.icon = AppTheme.icon(&"GitCompare")
	_compare_button.tooltip_text = tr("Read %s beside %s in Compare") % [_shown, into]
	var checking: bool = _preview.is_empty() and _failure.is_empty()
	var up_to_date: bool = bool(_preview.get("up_to_date", false))
	var final: bool = not _failure.is_empty() or up_to_date
	# Only with something to merge (and once that is known).
	_compare_button.visible = not checking and not final and not landing
	_checking.visible = checking
	_set_spinning(checking)
	_final.visible = final
	if checking or final:
		_clear_badges()
	_note.visible = false
	_incoming.visible = false
	_stack_box.visible = false
	_stack_rows.visible = false
	_picker.visible = not final
	for id: String in _segments:
		_segments[id].disabled = checking
		_segments[id].tooltip_text = ""
	_show_strategy()
	if checking:
		_message.visible = false
		_conflicts.visible = false
		_commits.visible = false
		ok.text = tr("Land") if landing else tr("Merge")
		ok.icon = AppTheme.icon(&"GitMerge")
		ok.disabled = true
		ok.tooltip_text = tr("Checking for conflicts…")
		_fit_later()
		return
	if final:
		var failed: bool = not _failure.is_empty()
		_final_icon.texture = AppTheme.tintable_icon(&"StatusWarning" if failed else &"StatusSuccess")
		_final_icon.modulate = get_theme_color(&"error_color" if failed else &"success_color", BADGE)
		_final_label.text = _failure if failed else tr("%s already has everything in %s") % [into, _shown]
		_message.visible = false
		_conflicts.visible = false
		_commits.visible = false
		ok.visible = false
		cancel_button_text = tr("Close")
		_fit_later()
		return
	var p: Dictionary = _preview
	var can_ff: bool = bool(p["can_ff"])
	if not can_ff:
		_segments["ff"].disabled = true
		_segments["ff"].tooltip_text = tr("%s has commits %s doesn't") % [into, _shown]
	var rebase_reason: String = _rebase_reason(p)
	_segments["rebase"].disabled = not rebase_reason.is_empty()
	_segments["rebase"].tooltip_text = rebase_reason
	if _segments[_strategy].disabled:
		_strategy = "merge"
		rebasing = false
		if not landing:
			title = tr("Merge into %s") % into
		_set_route_tooltip("")
	_show_strategy()
	if rebasing:
		_render_rebase(p, into)
		return
	var conflicts: Array = p["conflicts"]
	var overlap: PackedStringArray = p["overlap"]
	var count: int = int(p["commit_count"])
	# Badges: what the preview found.
	_clear_badges()
	if _strategy == "ff":
		_add_badge(&"GitFastForward", tr("Fast-forward"), &"accent",
				tr("%s moves to %s") % [into, _shown])
	elif conflicts.is_empty():
		_add_badge(&"StatusSuccess", tr("No conflicts"), &"success")
	else:
		_add_badge(&"GitConflict", tr("Conflicts"), &"error")
	_add_badge(&"FileList", _files(int(p["file_count"])), &"neutral")
	if landing:
		_add_land_badges()
	if not overlap.is_empty() and not (landing and land_site().is_empty()):
		_add_badge(&"StatusWarning", tr("%d shelved") % overlap.size(), &"warning",
				tr("The merge would overwrite these local changes. They go on a shelf first and come back after a clean merge; if it conflicts, they stay on the shelf until it is finished.")
				+ "\n" + "\n".join(overlap))
	_message.visible = _strategy == "merge"
	# Conflicts, then the commits (folded when there are conflicts).
	var with_conflicts: bool = not conflicts.is_empty() and _strategy != "ff"
	_conflicts.visible = with_conflicts
	if with_conflicts:
		_conflicts.set_title(tr("Conflicts"), conflicts.size())
		_fill_conflicts(conflicts)
	_commits.visible = count > 0
	if count > 0:
		_commits.set_title(tr("Commits"), count)
		_fill_commits(_commits, p["commits"], count)
		if not _commits.touched:
			_commits.set_folded(with_conflicts)
	# The primary button says what will happen.
	match _strategy:
		"merge":
			ok.text = tr("Merge and resolve…") if with_conflicts else tr("Create merge commit")
		"squash":
			ok.text = tr("Squash and resolve…") if with_conflicts else tr("Squash %s") % _commits_text(count)
		"ff":
			ok.text = tr("Fast-forward %s") % into
	if landing:
		_render_land(ok)
	elif not overlap.is_empty():
		ok.text = tr(String(SHELVE_FIRST[_strategy]))
	ok.icon = AppTheme.icon(_icon_of(_strategy))
	ok.disabled = false
	ok.tooltip_text = ""
	if landing:
		ok.tooltip_text = _land_block()
		ok.disabled = not ok.tooltip_text.is_empty()
	_fit_later()


## The worktree that has the target checked out (`RepoSession.worktrees`),
## where the merge runs, or {}: the landing one switches to it.
func land_site() -> Dictionary:
	for wt: Dictionary in session.worktrees():
		if String(wt["branch"]) == _land_target and not bool(wt["detached"]) and not bool(wt["prunable"]):
			return wt
	return {}


## Why it can't land on the target now, or "".
func _land_block() -> String:
	var site: Dictionary = land_site()
	if String(site.get("operation", "")).is_empty():
		return ""
	return tr("Finish what is in progress in %s first") % String(site["name"])


## Whether the merge stops before anything is deleted.
func _land_stops() -> bool:
	var conflicts: Array = _preview.get("conflicts", [])
	return _strategy == "squash" or (not conflicts.is_empty() and _strategy != "ff")


func _has_part(part: String) -> bool:
	return part != "remote" or not String(_land["remote"]).is_empty()


## Landing's own badges: files left out of it, and a target its remote is
## ahead of (as last fetched).
func _add_land_badges() -> void:
	var changed: int = int(_land["changed"])
	if changed > 0:
		var left_out: String = tr("Files with changes in %s are not part of what lands.") % String(_land["path"])
		if land_site().is_empty():
			left_out += "\n" + tr("No worktree has %s: this one switches to it, and its changes come along.") % _land_target
		_add_badge(&"StatusWarning", tr("%d not committed") % changed, &"warning", left_out)
	for ref: Dictionary in session.branch_refs():
		if String(ref["kind"]) == "branch" and String(ref["short_name"]) == _land_target and int(ref["behind"]) > 0:
			_add_badge(&"GitBehind", tr("%d behind %s") % [int(ref["behind"]), String(ref["upstream"])], &"warning",
					tr("As last fetched. Landing does not pull."))
	var why: String = _land_block()
	if not why.is_empty():
		_add_badge(&"StatusWarning", why, &"error")


## Then delete's chips, and the button's text once nothing stops the merge.
func _render_land(ok: Button) -> void:
	var overlap: PackedStringArray = _preview["overlap"]
	var shelving: bool = not overlap.is_empty() and not land_site().is_empty()
	var stops: bool = _land_stops()
	_delete_row.visible = not stops
	# A folder that stays ends up on the target.
	_note.visible = land_site().is_empty() and (stops or not _parts["folder"])
	_note.text = tr("%s switches to %s") % [String(_land["path"]).get_file(), _land_target]
	if stops:
		if shelving:
			ok.text = tr(String(SHELVE_FIRST[_strategy]))
		return
	var path: String = String(_land["path"])
	var changed: int = int(_land["changed"])
	var stacked: int = int(_land["stacked"])
	var folder: PackedStringArray = PackedStringArray()
	if changed > 0:
		folder.append((tr("%d shelved") if _parts["folder"] else tr("%d changed")) % changed)
	if bool(_land["locked"]):
		folder.append(tr("locked"))
	_chips["folder"].setup("folder", path.get_file(), "", " · ".join(folder), path)
	_chips["branch"].setup("branch", _shown, "", tr("%d stacked on it") % stacked if stacked > 0 else "", _shown)
	_chips["remote"].setup("remote", String(_land["remote"]), "", "", String(_land["remote"]))
	var width: float = float(get_theme_constant(&"width", THEME_TYPE)) - _delete_label.get_combined_minimum_size().x \
			- float(_delete_row.get_theme_constant(&"separation"))
	for part: String in _chips:
		_chips[part].visible = _has_part(part)
		_chips[part].on = _parts[part]
		_chips[part].fit(width)
	ok.text = tr(SHELVE_FIRST["land"]) if shelving else tr("Land") if land_parts().is_empty() \
			else tr("Land and delete")


## Why Rebase cannot be picked for preview `p`, or "".
func _rebase_reason(p: Dictionary) -> String:
	if String(session.current_branch()).is_empty():
		return tr("Check out a branch to rebase it")
	if bool(p.get("can_ff", false)):
		return tr("%s has no commits of its own: fast-forward instead") % _here()
	if not bool(p.get("can_rebase", false)):
		return tr("Nothing to rebase")
	return ""


## Rebase: what the check found, what it replays and what comes in.
func _render_rebase(p: Dictionary, into: String) -> void:
	var ok: Button = get_ok_button()
	_message.visible = false
	var changes: int = session.change_count()
	_clear_badges()
	var waiting: bool = _rebase.is_empty() and _rebase_failure.is_empty()
	_checking.visible = waiting
	_set_spinning(waiting)
	_final.visible = not _rebase_failure.is_empty()
	var stop: Dictionary = _rebase.get("stop", {})
	if not _rebase_failure.is_empty():
		_final_icon.texture = AppTheme.tintable_icon(&"StatusWarning")
		_final_icon.modulate = get_theme_color(&"error_color", BADGE)
		_final_label.text = _rebase_failure
	elif not waiting:
		if stop.is_empty():
			_add_badge(&"StatusSuccess", tr("No conflicts"), &"success")
		else:
			_add_badge(&"GitConflict", tr("Conflicts"), &"error")
		_add_badge(&"FileList", _files(int(p["file_count"])), &"neutral")
		if changes > 0 and not stack_moving():
			_add_badge(&"StatusWarning", tr("%d shelved") % changes, &"warning",
					tr("A rebase needs the local changes out of the way. They go on a shelf first and come back after a clean rebase; if it stops on conflicts, they stay on the shelf until it is finished."))
		var pushed: int = int(p.get("own_pushed", 0))
		if pushed > 0:
			_add_badge(&"StatusWarning", tr("Rewrites %d pushed") % pushed, &"warning",
					tr("These commits are already pushed: after the rebase, Sync offers a force push to replace them."))
		var merges: int = int(p.get("own_merges", 0))
		if merges > 0:
			_add_badge(&"GitMerge", tr("1 merge flattened") if merges == 1 else tr("%d merges flattened") % merges,
					&"neutral", tr("The rebase replays the commits without their merges."))
		if bool(_rebase.get("partial", false)):
			_note.text = tr("Checked the first %d") % int(_rebase.get("checked", 0))
			_note.visible = true
	# Where it stops, then what it replays, then what comes in (folded).
	var conflicts: Array = stop.get("conflicts", [])
	_conflicts.visible = not conflicts.is_empty()
	if not conflicts.is_empty():
		_conflicts.set_title(tr("Conflicts"), conflicts.size())
		_fill_conflicts(conflicts)
		var at: Label = Label.new()
		at.text = tr("Stops at “%s”") % String(stop["subject"])
		at.tooltip_text = "%s\n%s" % [at.text, String(stop["oid"])]
		at.mouse_filter = Control.MOUSE_FILTER_PASS
		at.theme_type_variation = &"DimLabel"
		at.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		_conflicts.add_row(at, "")
	var own: int = int(p.get("own_count", 0))
	_commits.visible = own > 0
	if own > 0:
		_commits.set_title(tr("To replay"), own)
		_fill_commits(_commits, p["own_commits"], own)
		if not _commits.touched:
			_commits.set_folded(not conflicts.is_empty())
	var count: int = int(p["commit_count"])
	_incoming.visible = count > 0
	if count > 0:
		_incoming.set_title(tr("Incoming"), count)
		_fill_commits(_incoming, p["commits"], count)
		if not _incoming.touched:
			_incoming.set_folded(true)
	ok.text = tr("Rebase and resolve…") if not conflicts.is_empty() else tr("Rebase %s") % into
	if changes > 0:
		ok.text = tr(String(SHELVE_FIRST["rebase"]))
	ok.icon = AppTheme.icon(&"GitRebase")
	ok.disabled = waiting or not _rebase_failure.is_empty()
	ok.tooltip_text = tr("Checking for conflicts…") if waiting else _rebase_failure
	_render_stack(ok)
	_fit_later()


## Cherry-pick: the commits' chip, what the check found, the two ways to
## apply them, where it stops and the commits.
func _render_pick() -> void:
	var into: String = _here()
	var ok: Button = get_ok_button()
	title = tr("Cherry-pick onto %s") % into
	_set_route_tooltip("")
	_pick_label.text = _shown
	_here_label.text = into
	ok.visible = true
	cancel_button_text = tr("Cancel")
	_compare_button.visible = false
	_message.visible = false
	_incoming.visible = false
	_stack_box.visible = false
	_stack_rows.visible = false
	_note.visible = false
	var checking: bool = _pick.is_empty() and _pick_failure.is_empty()
	var to_pick: PackedStringArray = _pick.get("to_pick", PackedStringArray())
	var rows: Array = _pick.get("rows", [])
	var final: bool = not _pick_failure.is_empty() or (not checking and to_pick.is_empty())
	_checking.visible = checking
	_set_spinning(checking)
	_final.visible = final
	_clear_badges()
	_picker.visible = not final
	for entry: Array in PICK_STRATEGIES:
		var id: String = entry[0]
		_segments[id].disabled = checking
		_segments[id].tooltip_text = ""
	_show_strategy()
	var subjects: PackedStringArray = PackedStringArray()
	for row: Dictionary in rows:
		subjects.append(String(row["subject"]))
	_pick_chip.tooltip_text = "\n".join(subjects)
	if checking:
		_conflicts.visible = false
		_commits.visible = false
		ok.text = tr("Cherry-pick")
		ok.icon = AppTheme.icon(&"GitCherryPick")
		ok.disabled = true
		ok.tooltip_text = tr("Checking for conflicts…")
		_fit_later()
		return
	if final:
		var failed: bool = not _pick_failure.is_empty()
		_final_icon.texture = AppTheme.tintable_icon(&"StatusWarning" if failed else &"StatusSuccess")
		_final_icon.modulate = get_theme_color(&"error_color" if failed else &"success_color", BADGE)
		_final_label.text = _pick_failure if failed else tr("%s already has these changes") % into
		_conflicts.visible = false
		_commits.visible = not failed and not rows.is_empty()
		if _commits.visible:
			_commits.set_title(tr("Commits"), rows.size())
			_fill_commits(_commits, rows, rows.size())
		ok.visible = false
		cancel_button_text = tr("Close")
		_fit_later()
		return
	var stop: Dictionary = _pick.get("stop", {})
	var conflicts: Array = stop.get("conflicts", [])
	var overlap: PackedStringArray = _pick.get("overlap", PackedStringArray())
	# Several commits stopping on a conflict can't be left in Changes: git
	# would stop half way with nothing in progress to carry on from.
	var leave_reason: String = ""
	if to_pick.size() > 1 and not conflicts.is_empty():
		leave_reason = tr("Stops at “%s”: pick as commits") % String(stop["subject"])
	_segments["changes"].disabled = not leave_reason.is_empty()
	_segments["changes"].tooltip_text = leave_reason
	if _segments[_strategy].disabled:
		_strategy = "pick"
	_show_strategy()
	var leaving: bool = _strategy == "changes"
	if conflicts.is_empty():
		_add_badge(&"StatusSuccess", tr("No conflicts"), &"success")
	else:
		_add_badge(&"GitConflict", tr("Conflicts"), &"error")
	_add_badge(&"FileList", _files(int(_pick.get("file_count", 0))), &"neutral")
	if not overlap.is_empty() and not leaving:
		_add_badge(&"StatusWarning", tr("%d shelved") % overlap.size(), &"warning",
				tr("The cherry-pick would overwrite these local changes. They go on a shelf first and come back after a clean pick; if it conflicts, they stay on the shelf until it is finished.")
				+ "\n" + "\n".join(overlap))
	if bool(_pick.get("partial", false)):
		_note.text = tr("Checked the first %d") % int(_pick.get("checked", 0))
		_note.visible = true
	_conflicts.visible = not conflicts.is_empty()
	if not conflicts.is_empty():
		_conflicts.set_title(tr("Conflicts"), conflicts.size())
		_fill_conflicts(conflicts)
		if rows.size() > 1:
			var at: Label = Label.new()
			at.text = tr("Stops at “%s”") % String(stop["subject"])
			at.tooltip_text = "%s\n%s" % [at.text, String(stop["oid"])]
			at.mouse_filter = Control.MOUSE_FILTER_PASS
			at.theme_type_variation = &"DimLabel"
			at.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
			_conflicts.add_row(at, "")
	var n: int = to_pick.size()
	_commits.visible = true
	_commits.set_title(tr("Commits"), rows.size())
	_fill_commits(_commits, rows, rows.size())
	if not _commits.touched:
		_commits.set_folded(not conflicts.is_empty() and rows.size() > 1)
	if leaving:
		ok.text = tr("Bring into Changes and resolve…") if not conflicts.is_empty() \
				else tr("Bring into Changes") if n == 1 else tr("Bring %d commits into Changes") % n
		ok.icon = AppTheme.icon(&"FileList")
	else:
		ok.text = tr("Cherry-pick and resolve…") if not conflicts.is_empty() \
				else tr("Cherry-pick") if n == 1 else tr("Cherry-pick %d commits") % n
		if not overlap.is_empty():
			ok.text = tr(String(SHELVE_FIRST["pick"]))
		ok.icon = AppTheme.icon(&"GitCherryPick")
	ok.disabled = false
	ok.tooltip_text = ""
	_fit_later()


## Presses the segment of the strategy, and only it.
func _show_strategy() -> void:
	for id: String in _segments:
		_segments[id].set_pressed_no_signal(id == _strategy)


func _start() -> void:
	if not _picks.is_empty():
		var to_pick: PackedStringArray = _pick.get("to_pick", PackedStringArray())
		if to_pick.is_empty():
			return
		var touched: PackedStringArray = _pick.get("overlap", PackedStringArray())
		pick_requested.emit(to_pick, _shown, _strategy == "changes", not touched.is_empty())
		return
	if _preview.is_empty() or bool(_preview.get("up_to_date", false)):
		return
	var overlap: PackedStringArray = _preview.get("overlap", PackedStringArray())
	var message: String = _message.text if _strategy == "merge" else ""
	var shelve: bool = session.change_count() > 0 if _strategy == "rebase" else not overlap.is_empty()
	if is_landing():
		if _land_block().is_empty():
			land_requested.emit(_land, _land_target, _strategy, message, shelve, land_parts())
		return
	if stack_moving():
		restack_requested.emit()
		return
	start_requested.emit(_target, _shown, _strategy, message, shelve)


## Closes the dialog and asks for its two sides in Compare, remembering
## the strategy for Compare's Merge….
func _compare() -> void:
	if _target.is_empty():
		return
	_compared = {"target": _target, "strategy": _strategy}
	hide()
	compare_requested.emit(_target)


# --- Move branches above ---------------------------------------------------------

func _stack_above() -> int:
	if session == null:
		return 0
	return stack_above_of(session.stack(), _target, _stack_check)


## How many other branches of `stack` (`RepoSession.stack`) Restack would
## move with its current branch, when that branch sits directly on the
## stack's base and is rebased onto `target`, the base (or what Restack goes
## onto); 0 otherwise (no box). `check`, once loaded, counts what moves.
static func stack_above_of(stack: Dictionary, target: String, check: Dictionary) -> int:
	if stack.is_empty():
		return 0
	var on_base: bool = false
	for member: Dictionary in stack["chain"]:
		if bool(member["current"]):
			on_base = String(member["parent"]) == String(stack["base"]) and not bool(member["parent_gone"]) \
					and String(member["merged"]).is_empty()
	var shown: String = target.trim_prefix("refs/heads/").trim_prefix("refs/remotes/")
	if not on_base or not (shown == String(stack["base"]) or shown == String(stack["onto"])):
		return 0
	if not check.is_empty():
		return maxi(0, StackFlows.moving_count(check) - 1)
	return (stack["members"] as PackedStringArray).size() - 1


## Whether the rebase moves the branches above too (Rebase picked, the box
## shown and on).
## The restack check job this dialog waits on, or -1 (for tests).
func stack_check_job() -> int:
	return _stack_job


func stack_moving() -> bool:
	return _strategy == "rebase" and _stack_box.button_pressed and _stack_above() > 0


func _on_stack_check() -> void:
	if not visible or _stack_job < 0 or not _stack_check.is_empty():
		return
	var found: Dictionary = session.restack_check()
	if String(found.get("branch", "")) != session.current_branch() or String(found.get("scope", "")) != "stack":
		return
	_stack_check = found
	_render()


## The box and, while it is on, the branches it also moves, what blocks it
## and the button ("Restack 3 branches").
func _render_stack(ok: Button) -> void:
	var above: int = _stack_above()
	_stack_box.visible = above > 0
	_stack_box.text = tr("Move branches above (%d)") % above
	_stack_rows.visible = stack_moving()
	for child: Node in _stack_rows.get_children():
		_stack_rows.remove_child(child)
		child.queue_free()
	if not stack_moving():
		return
	ok.icon = AppTheme.icon(&"GitStack")
	if _stack_check.is_empty():
		var waiting: StackRow = StackRow.new(&"GitBranch", "", [{"text": tr("Checking…"), "busy": true}], true)
		_stack_rows.add_child(waiting)
		ok.text = tr("Restack")
		ok.disabled = true
		ok.tooltip_text = tr("Checking for conflicts…")
		return
	for row: StackRow in StackFlows.rows_of(_stack_check, session.current_branch()):
		_stack_rows.add_child(row)
	var conflict: Dictionary = _stack_check["conflict"]
	if bool(conflict.get("switches", false)):
		_stack_rows.add_child(_stack_line(tr("Runs here: switches this worktree to %s") % String(conflict["branch"]),
				&"DimLabel"))
	var blockers: Array = _stack_check["blockers"]
	for blocker: Dictionary in blockers:
		_stack_rows.add_child(_stack_line(StackFlows.blocker_text(blocker, session), &"WarningLabel"))
	var moving: int = StackFlows.moving_count(_stack_check)
	ok.text = tr("Restack and resolve…") if not conflict.is_empty() \
			else tr("Restack 1 branch") if moving == 1 else tr("Restack %d branches") % moving
	var reason: String = StackFlows.blocker_text(blockers[0] as Dictionary, session) if not blockers.is_empty() \
			else tr("Stack is up to date") if moving == 0 else ""
	ok.disabled = not reason.is_empty()
	ok.tooltip_text = reason


func _stack_line(text: String, variation: StringName) -> Label:
	var label: Label = Label.new()
	label.text = text
	label.theme_type_variation = variation
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	return label


## The box and the lines under it: each row's branch with its facts, then
## the Runs here and blocker lines (for tests and screenshots).
func stack_box() -> CheckBox:
	return _stack_box


func stack_lines() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	if not _stack_rows.visible:
		return out
	for child: Node in _stack_rows.get_children():
		if child.is_queued_for_deletion():
			continue
		if child is StackRow:
			var row: StackRow = child as StackRow
			out.append("%s: %s" % [row.branch_name(), ", ".join(row.fact_texts())])
		elif child is Label:
			out.append((child as Label).text)
	return out


## The footer's Compare button (for tests and screenshots).
func compare_button() -> Button:
	return _compare_button


## The preview as it arrived (for RepoOps: the squash's commit subjects).
func preview() -> Dictionary:
	return _preview


func _fill_conflicts(conflicts: Array) -> void:
	_conflicts.clear_rows()
	var color: Color = get_theme_color(FileRowPainter.CODE_COLORS["U"], FileRowPainter.THEME_TYPE)
	for conflict: Dictionary in conflicts:
		var path: String = String(conflict["path"])
		var row: HBoxContainer = HBoxContainer.new()
		var icon: TextureRect = _icon_rect(&"FileConflict")
		icon.modulate = color
		row.add_child(icon)
		var label: Label = Label.new()
		label.text = path
		label.tooltip_text = path
		label.mouse_filter = Control.MOUSE_FILTER_PASS
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		row.add_child(label)
		_conflicts.add_row(row, path)


## A row per commit as History's compact rows have it: avatar, subject,
## then author and age (dim); the hash is in the subject's tooltip.
func _fill_commits(section: MergeSection, commits: Array, count: int) -> void:
	section.clear_rows()
	if section == _commits:
		_applied.clear()
	var now: int = int(Time.get_unix_time_from_system())
	var side: float = float(get_theme_constant(&"avatar_size", THEME_TYPE))
	for commit: Dictionary in commits:
		var row: HBoxContainer = HBoxContainer.new()
		var avatar: AvatarView = AvatarView.new(String(commit["author"]), String(commit.get("email", "")), side)
		avatar.session = session
		avatar.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		row.add_child(avatar)
		var subject: Label = Label.new()
		subject.text = String(commit["subject"])
		subject.tooltip_text = "%s\n%s" % [subject.text, String(commit["oid"])]
		subject.mouse_filter = Control.MOUSE_FILTER_PASS
		subject.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		subject.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		row.add_child(subject)
		var who: Label = Label.new()
		who.text = "%s · %s" % [String(commit["author"]), RepoOps.ago(now - int(commit["time"]))]
		who.theme_type_variation = &"DimLabel"
		row.add_child(who)
		# A cherry-pick's commit the branch already has: dimmed, left out.
		if bool(commit.get("applied", false)):
			who.text = tr("Already in %s") % _here()
			row.modulate.a = 0.5
			row.tooltip_text = tr("%s already has this change; it is left out") % _here()
			_applied.append(ShortHash.of(String(commit["oid"])))
		section.add_row(row, ShortHash.of(String(commit["oid"])))
	if count > commits.size():
		var more: Label = Label.new()
		more.text = tr("and %d more") % (count - commits.size())
		more.theme_type_variation = &"DimLabel"
		section.add_row(more, "")


## A tinted pill: `icon` and `text` in the colour of `tone` (`success`,
## `error`, `accent`, `warning`, `neutral`).
func _add_badge(icon: StringName, text: String, tone: StringName, tooltip: String = "") -> void:
	var badge: PanelContainer = PanelContainer.new()
	badge.add_theme_stylebox_override(&"panel", get_theme_stylebox(tone, BADGE))
	badge.set_meta(&"text", text)
	badge.set_meta(&"tone", tone)
	badge.tooltip_text = tooltip
	var color: Color = get_theme_color(StringName(String(tone) + "_color"), BADGE)
	var row: HBoxContainer = HBoxContainer.new()
	row.add_theme_constant_override(&"separation", get_theme_constant(&"separation", BADGE))
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var side: float = float(get_theme_constant(&"icon_size", BADGE))
	var rect: TextureRect = TextureRect.new()
	rect.texture = AppTheme.tintable_icon(icon)
	rect.modulate = color
	rect.custom_minimum_size = Vector2(side, side)
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	rect.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	row.add_child(rect)
	var label: Label = Label.new()
	label.text = text
	label.add_theme_color_override(&"font_color", color)
	label.add_theme_font_size_override(&"font_size", get_theme_font_size(&"font_size", BADGE))
	row.add_child(label)
	badge.add_child(row)
	badge.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_head.add_child(badge)
	_badges.append(badge)


func _clear_badges() -> void:
	for badge: Control in _badges:
		_head.remove_child(badge)
		badge.queue_free()
	_badges.clear()


## The tooltip of the branches in the first row.
func _set_route_tooltip(text: String) -> void:
	_from.tooltip_text = text
	_to.tooltip_text = text


func _set_spinning(on: bool) -> void:
	if on and _spin == null:
		_spin = _spinner.create_tween().set_loops()
		_spin.tween_property(_spinner, "rotation", TAU, 1.0).from(0.0)
	elif not on and _spin != null:
		_spin.kill()
		_spin = null
		_spinner.rotation = 0.0


## Fills a chip that opens a list: `icon`, `label` and ▾ in `row`.
func _fill_chip_button(button: Button, row: HBoxContainer, icon: TextureRect, label: Label) -> void:
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_child(icon)
	row.add_child(label)
	var arrow_down: TextureRect = _icon_rect(&"GuiTreeArrowDown")
	arrow_down.texture = AppTheme.ARROW_DOWN
	arrow_down.modulate.a = 0.6
	row.add_child(arrow_down)
	button.add_child(row)
	row.minimum_size_changed.connect(_size_chip.bind(button, row))


## Such a chip's size follows its row.
func _size_chip(button: Button, row: HBoxContainer) -> void:
	var box: StyleBox = button.get_theme_stylebox(&"normal")
	var inner: Vector2 = row.get_combined_minimum_size()
	button.custom_minimum_size = inner + box.get_minimum_size()
	row.position = Vector2(box.get_margin(SIDE_LEFT), box.get_margin(SIDE_TOP))
	row.size = inner


func _fit_later() -> void:
	_fit.call_deferred()


## Shrinks the dialog to its rows at its width, and centres it again.
func _fit() -> void:
	if not visible:
		return
	size = Vector2i(maxi(size.x, get_theme_constant(&"width", THEME_TYPE)), 0)
	move_to_center()


func _apply_theme() -> void:
	_box.add_theme_constant_override(&"separation", get_theme_constant(&"separation", THEME_TYPE))
	var gap: int = get_theme_constant(&"gap", BADGE)
	_head.add_theme_constant_override(&"h_separation", gap)
	_head.add_theme_constant_override(&"v_separation", gap)
	var chip_size: int = get_theme_font_size(&"chip_font_size", THEME_TYPE)
	for label: Label in [_source_label, _here_label, _pick_label, _target_label]:
		label.add_theme_font_size_override(&"font_size", chip_size)
	var rows: int = get_theme_constant(&"list_rows", THEME_TYPE)
	var row_height: int = get_theme_constant(&"row_height", THEME_TYPE)
	for section: MergeSection in [_conflicts, _commits, _incoming]:
		section.max_height = float(rows * row_height)
		section.row_height = float(row_height)
	_size_chip(_source_button, _source_row)
	_size_chip(_target_button, _target_row)


func _icon_rect(icon: StringName) -> TextureRect:
	var rect: TextureRect = TextureRect.new()
	var side: float = 16.0
	rect.texture = AppTheme.icon(icon)
	rect.custom_minimum_size = Vector2(side, side)
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	rect.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	rect.pivot_offset = Vector2(side, side) / 2.0
	rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return rect


static func _icon_of(id: String) -> StringName:
	for entry: Array in STRATEGIES + PICK_STRATEGIES:
		if String(entry[0]) == id:
			return entry[2]
	return &"GitMerge"


## The icon of a merge target: a tag, a remote branch, a commit or a branch.
static func _ref_icon(target: String) -> StringName:
	if target.begins_with("refs/tags/"):
		return &"GitTag"
	if target.begins_with("refs/remotes/"):
		return &"GitRemote"
	if target.is_valid_hex_number() and target.length() >= 7:
		return &"GitCommit"
	return &"GitBranch"


static func _clear(parent: Node) -> void:
	for child: Node in parent.get_children():
		parent.remove_child(child)
		child.queue_free()


## "1 file", "3 files".
func _files(n: int) -> String:
	return tr("1 file") if n == 1 else tr("%d files") % n


## "1 commit", "3 commits".
func _commits_text(n: int) -> String:
	return tr("1 commit") if n == 1 else tr("%d commits") % n
