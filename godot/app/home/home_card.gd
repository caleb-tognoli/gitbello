class_name HomeCard
extends Button
## One card of Home's grid (UX.md Home), always three lines tall. A
## repository: its name with the pin, its SSH host and when it was last opened
## (⋯ in its place under the mouse or the focus); its main worktree's branch,
## marker and commits to push and pull; then how many linked worktrees it has
## and how many need attention, a button that lists them. What is wrong
## takes the second line and its buttons the third. A clone: its name, its
## progress or what failed, and Retry and Edit….

## ⋯ was pressed: the menu opens at screen position `at` (its top right).
signal menu_requested(at: Vector2)
## The worktrees line was pressed.
signal worktrees_requested()

const THEME_TYPE: StringName = &"Home"

## The repository's folder or URL, or the clone's destination.
var path: String = ""
## The clone job this card follows, or -1 on a repository's card.
var job: int = -1
## The library's operations, for the buttons.
var ops: LibraryOps = null

var _box: MarginContainer = MarginContainer.new()
var _head: HBoxContainer = _line("Head")
var _status: HBoxContainer = _line("Status")
var _foot: HBoxContainer = _line("Foot")
var _name: Label = null
var _chip: HostChip = null
## What ⋯ stands in for: when it was last opened, or the "open" chip.
var _time: Label = null
var _more: Button = null
## The second line's label that is cut short when it doesn't fit.
var _fitted: Label = null
var _progress: ProgressBar = null


func _init() -> void:
	theme_type_variation = &"HomeCard"
	add_to_group(AutoScroll.OWN_MIDDLE_CLICK)
	size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_foot.theme_type_variation = &"HomeCardFoot"
	_box.theme_type_variation = &"HomeCardBox"
	_box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var lines: VBoxContainer = VBoxContainer.new()
	lines.theme_type_variation = &"ChoiceRowLines"
	lines.mouse_filter = Control.MOUSE_FILTER_IGNORE
	for line: HBoxContainer in [_head, _status, _foot]:
		lines.add_child(line)
	_box.add_child(lines)
	add_child(_box)


func _ready() -> void:
	resized.connect(_fit)
	# Hover and focus both redraw the card.
	draw.connect(_check_more)
	_apply_theme()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_apply_theme()


func _apply_theme() -> void:
	var line_height: float = float(get_theme_constant(&"card_line", THEME_TYPE))
	for line: HBoxContainer in [_head, _status, _foot]:
		line.custom_minimum_size.y = line_height
	custom_minimum_size = Vector2(float(get_theme_constant(&"card_width", THEME_TYPE)),
			3.0 * line_height + float(_box.get_theme_constant(&"margin_top") + _box.get_theme_constant(&"margin_bottom")))
	_queue_fit()


# --- A repository -----------------------------------------------------------

## Fills the first line from library entry `row`, named `title`; `is_open`:
## a tab shows it.
func show_repo(row: Dictionary, title: String, is_open: bool) -> void:
	path = String(row["path"])
	set_meta(&"path", path)
	tooltip_text = shown_path(path)
	_clear(_head)
	if bool(row["pinned"]):
		_icon(_head, &"Pin").name = "Pin"
	_name = _label(_head, "Name", title, &"HomeRowName")
	_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_chip = HostChip.for_path(path)
	if _chip != null:
		_head.add_child(_chip)
	_space(_head)
	if is_open:
		_time = _label(_head, "Open", tr("open"), &"HomeOpenChip")
	else:
		_time = _label(_head, "Time", ago(int(row["last_opened_at"])), &"DimLabel")
	_more = _icon_button(_head, "More", &"More", tr("More"), func() -> void:
		menu_requested.emit(_more.get_screen_position() + _more.size))
	_more.hide()
	_queue_fit()


## Fills the second line from `summary` (`Core.repo_summary`) and the third
## from `worktrees` (`Core.home_worktrees`), or from what is wrong.
func show_summary(summary: Dictionary, worktrees: Array[Dictionary]) -> void:
	_clear(_status)
	_clear(_foot)
	_fitted = null
	tooltip_text = shown_path(path)
	if summary.is_empty():
		return
	var failure: Dictionary = summary.get("connect", {})
	if _chip != null:
		_chip.dimmed = not failure.is_empty()
	var error: Dictionary = summary["error"]
	if not failure.is_empty():
		_show_connect_error(failure)
	elif bool(summary["missing"]):
		_show_error("Error", tr("Folder missing"))
		_text_button("Locate…", func() -> void: ops.relocate(path))
		_text_button("Remove", func() -> void: ops.remove(path))
	elif String(error.get("kind", "")) == "unsafe_repository":
		_show_error("Error", tr("Not trusted"), tr(WorktreeView.UNTRUSTED_TEXT))
		_text_button("Trust", func() -> void: ops.trust(path))
	elif not error.is_empty():
		_show_error("Error", tr("Not a repository"))
	else:
		_show_branch(summary)
		_show_worktrees(worktrees)
	_queue_fit()


func _show_branch(summary: Dictionary) -> void:
	_icon(_status, &"GitBranch")
	var branch: String = String(summary["branch"])
	_fitted = _label(_status, "Branch", branch if not branch.is_empty() else tr("detached"), &"HomeBranch")
	_fitted.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	var changes: int = int(summary["changes"])
	var marker: StringName = StatusMarker.of_summary(bool(summary["conflicts"]), changes)
	if marker != &"":
		StatusMarker.make(marker, _status).name = "Marker"
	if int(summary["ahead"]) > 0 or int(summary["behind"]) > 0:
		var counts: SyncCounts = SyncCounts.new()
		counts.name = "Counts"
		counts.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		counts.set_counts(int(summary["ahead"]), int(summary["behind"]))
		_status.add_child(counts)
	if changes > 0:
		tooltip_text += "\n" + (tr("%d changed files") % changes if changes != 1 else tr("1 changed file"))


## The third line: how many linked worktrees there are, how many of them have
## conflicts and how many changes. Nothing without linked worktrees.
func _show_worktrees(worktrees: Array[Dictionary]) -> void:
	if worktrees.is_empty():
		return
	var conflicts: int = 0
	var changed: int = 0
	for worktree: Dictionary in worktrees:
		if bool(worktree["conflict"]):
			conflicts += 1
		elif int(worktree["changed"]) > 0:
			changed += 1
	var button: Button = Button.new()
	button.name = "Worktrees"
	button.theme_type_variation = &"HomeCardButton"
	button.focus_mode = Control.FOCUS_NONE
	button.mouse_filter = Control.MOUSE_FILTER_PASS
	button.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	button.pressed.connect(func() -> void: worktrees_requested.emit())
	var line: HBoxContainer = _line("Items")
	button.add_child(line)
	_foot.add_child(button)
	_icon(line, &"GitWorktree")
	_label(line, "Total", str(worktrees.size()), &"HomeBranch")
	var tip: PackedStringArray = PackedStringArray([tr("1 worktree") if worktrees.size() == 1
			else tr("%d worktrees") % worktrees.size()])
	if conflicts > 0:
		StatusMarker.make(StatusMarker.CONFLICT, line)
		_label(line, "Conflicts", str(conflicts), &"HomeBranch")
		tip.append(tr("%d with conflicts") % conflicts)
	if changed > 0:
		StatusMarker.make(StatusMarker.CHANGES, line)
		_label(line, "Changed", str(changed), &"HomeBranch")
		tip.append(tr("%d with changes") % changed)
	button.tooltip_text = "\n".join(tip)
	# A button's children don't size it.
	var style: StyleBox = button.get_theme_stylebox(&"normal")
	line.position = Vector2(style.get_margin(SIDE_LEFT), style.get_margin(SIDE_TOP))
	button.custom_minimum_size = line.get_combined_minimum_size() + style.get_minimum_size()


## The worktrees line, or null without linked worktrees (the popover's anchor).
func worktrees_button() -> Button:
	return _foot.get_node_or_null(^"Worktrees") as Button


## A repository on an SSH host that couldn't be read: the error's short
## label (ssh's message as its tooltip), with Retry when the host can't be
## reached and Trust for an unknown host key.
func _show_connect_error(error: Dictionary) -> void:
	_show_error("Connect", HostChip.error_text(error), HostChip.error_tooltip(error))
	var host: String = String(error.get("host", ""))
	match String(error.get("class", "")):
		"unreachable":
			_text_button("Retry", func() -> void: Core.retry_ssh_host(host))
		"unknown_host_key":
			var fingerprint: String = String(error.get("fingerprint", ""))
			_text_button("Trust", func() -> void: Core.trust_ssh_host(host, fingerprint))


# --- A clone ----------------------------------------------------------------

## Fills the card from `clone` (`LibraryOps.clones`): its progress with
## Cancel, or what failed with Retry, Edit… and Dismiss.
func show_clone(clone: Dictionary) -> void:
	job = int(clone["job"])
	path = String(clone["path"])
	# Not a button itself: only what is on it is pressed.
	disabled = true
	focus_mode = Control.FOCUS_NONE
	tooltip_text = "%s\n%s" % [String(clone["url"]), shown_path(path)]
	for line: HBoxContainer in [_head, _status, _foot]:
		_clear(line)
	_fitted = null
	_progress = null
	var error: String = String(clone["error"])
	_icon(_head, &"GitFetch")
	_name = _label(_head, "Name", String(clone["name"]), &"HomeRowName")
	_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_chip = HostChip.for_path(path)
	if _chip != null:
		_head.add_child(_chip)
	_space(_head)
	if error.is_empty():
		_icon_button(_head, "Cancel", &"Close", tr("Cancel"), func() -> void: ops.cancel_clone(job))
		_progress = ProgressBar.new()
		_progress.show_percentage = false
		_progress.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		_progress.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		_progress.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_status.add_child(_progress)
		var progress_text: Label = _label(_foot, "Text", "", &"DimLabel")
		progress_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		progress_text.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		show_clone_progress(clone)
	else:
		_icon_button(_head, "Dismiss", &"Close", tr("Dismiss"), func() -> void: ops.dismiss_clone(job))
		_show_error("Error", error, String(clone.get("details", error)))
		# A wrong address fails the same way again: only Edit… helps.
		if String(clone.get("kind", "")) != "remote_not_found":
			_text_button("Retry", func() -> void: ops.retry_clone(job))
		_text_button("Edit…", func() -> void: ops.edit_clone(job))
		if not Core.ssh_location(path).is_empty():
			_space(_foot)
			_icon_button(_foot, "Terminal", &"Terminal", tr("Open terminal"),
					func() -> void: ops.open_clone_terminal(job))
	_queue_fit()


## Moves a running clone's bar and text: the card stays, so its × can be
## pressed while git reports.
func show_clone_progress(clone: Dictionary) -> void:
	if _progress == null:
		return
	_progress.indeterminate = int(clone["percent"]) < 0
	_progress.value = maxf(0.0, float(clone["percent"]))
	(_foot.get_node(^"Text") as Label).text = String(clone["text"])


## Whether a clone's card shows it running.
func is_cloning() -> bool:
	return _progress != null


# --- Lines ------------------------------------------------------------------

func _show_error(node_name: String, message: String, tooltip: String = "") -> void:
	_icon(_status, &"StatusWarning")
	_fitted = _label(_status, node_name, message, &"ErrorLabel")
	_fitted.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	if not tooltip.is_empty():
		_fitted.tooltip_text = tooltip
		_fitted.mouse_filter = Control.MOUSE_FILTER_PASS


static func _line(node_name: String) -> HBoxContainer:
	var line: HBoxContainer = HBoxContainer.new()
	line.name = node_name
	line.theme_type_variation = &"HomeCardLine"
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return line


func _clear(line: HBoxContainer) -> void:
	for child: Node in line.get_children():
		line.remove_child(child)
		child.queue_free()


func _label(line: HBoxContainer, node_name: String, shown: String, variation: StringName) -> Label:
	var label: Label = Label.new()
	label.name = node_name
	label.text = shown
	label.theme_type_variation = variation
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	line.add_child(label)
	return label


func _icon(line: HBoxContainer, icon_name: StringName) -> TextureRect:
	var picture: TextureRect = TextureRect.new()
	line.add_child(picture)
	var side: float = float(get_theme_constant(&"icon_size", THEME_TYPE))
	picture.custom_minimum_size = Vector2(side, side)
	picture.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	picture.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	picture.mouse_filter = Control.MOUSE_FILTER_IGNORE
	picture.texture = AppTheme.icon(icon_name)
	return picture


func _space(line: HBoxContainer) -> void:
	var space: Control = Control.new()
	space.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	space.mouse_filter = Control.MOUSE_FILTER_IGNORE
	line.add_child(space)


func _text_button(label: String, run: Callable) -> void:
	var button: Button = Button.new()
	button.name = label.trim_suffix("…")
	button.text = tr(label)
	button.theme_type_variation = &"HomeCardButton"
	button.focus_mode = Control.FOCUS_NONE
	button.mouse_filter = Control.MOUSE_FILTER_PASS
	button.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	button.pressed.connect(run)
	_foot.add_child(button)


## An icon button. The mouse filter passes, so the card stays hovered under it.
func _icon_button(line: HBoxContainer, node_name: String, icon_name: StringName, tooltip: String,
		run: Callable) -> Button:
	var button: Button = Button.new()
	button.name = node_name
	button.icon = AppTheme.icon(icon_name)
	button.tooltip_text = tooltip
	button.theme_type_variation = &"HomeCardIconButton"
	button.focus_mode = Control.FOCUS_NONE
	button.mouse_filter = Control.MOUSE_FILTER_PASS
	button.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	button.pressed.connect(run)
	line.add_child(button)
	return button


# --- Hover and widths -------------------------------------------------------

func _check_more() -> void:
	if _more != null and _more.visible != _wants_more():
		_update_more.call_deferred()


func _wants_more() -> bool:
	return is_hovered() or has_focus(true)


func _update_more() -> void:
	_more.visible = _wants_more()
	_time.visible = not _more.visible
	_fit()


func _queue_fit() -> void:
	if is_node_ready():
		_fit.call_deferred()


## Gives the name and the second line's text their own width, or what is left
## of the line when that is less: what follows sits right after them.
func _fit() -> void:
	var inner: float = size.x - float(_box.get_theme_constant(&"margin_left") + _box.get_theme_constant(&"margin_right"))
	if _name != null:
		_fit_head(inner)
	if _fitted != null:
		_fit_label(_fitted, inner)


## The name keeps a readable width beside an SSH host: the time gives way
## first, then the host's name is cut short.
func _fit_head(inner: float) -> void:
	if _chip != null:
		_chip.set_room(INF)
		var wanted: float = minf(_natural_width(_name), float(get_theme_constant(&"card_name_min", THEME_TYPE)))
		if _time != null and _time.name == &"Time":
			_time.visible = not _more.visible
			if _time.visible and _room_beside(_name, inner) < wanted:
				_time.hide()
		var short: float = wanted - _room_beside(_name, inner)
		if short > 0.0:
			_chip.set_room(_chip.get_combined_minimum_size().x - short)
	_fit_label(_name, inner)


func _fit_label(label: Label, inner: float) -> void:
	label.custom_minimum_size.x = clampf(_natural_width(label), 0.0, maxf(_room_beside(label, inner), 0.0))


static func _natural_width(label: Label) -> float:
	return ceilf(label.get_theme_font(&"font").get_string_size(label.text,
			HORIZONTAL_ALIGNMENT_LEFT, -1, label.get_theme_font_size(&"font_size")).x) + 1.0


## What the other controls of `label`'s line leave of `inner`.
func _room_beside(label: Label, inner: float) -> float:
	var gap: float = float(_head.get_theme_constant(&"separation"))
	for child: Node in label.get_parent().get_children():
		if child != label and (child as Control).visible:
			inner -= (child as Control).get_combined_minimum_size().x + gap
	return inner


# --- Texts ------------------------------------------------------------------

## How Home shows `repo`: `user@host:/path` on an SSH host, else as is.
static func shown_path(repo: String) -> String:
	return String(Core.ssh_location(repo).get("display", repo))


## "2 min ago", "yesterday"… for a unix time (-1: never).
static func ago(when: int) -> String:
	if when < 0:
		return TranslationServer.translate("Never opened")
	var seconds: int = maxi(0, int(Time.get_unix_time_from_system()) - when)
	if seconds < 60:
		return TranslationServer.translate("Just now")
	if seconds < 3600:
		return TranslationServer.translate("%d min ago") % floori(seconds / 60.0)
	if seconds < 86400:
		return TranslationServer.translate("%d h ago") % floori(seconds / 3600.0)
	var days: int = floori(seconds / 86400.0)
	if days == 1:
		return TranslationServer.translate("Yesterday")
	if days < 30:
		return TranslationServer.translate("%d days ago") % days
	return Time.get_date_string_from_unix_time(when)
