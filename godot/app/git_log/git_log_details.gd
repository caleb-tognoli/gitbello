class_name GitLogDetails
extends PanelContainer
## The selected action of the Git log (docs/GIT_LOG.md): what it did, when,
## for how long and where, then its git commands with what they printed.
## Commands that change something, and the one that failed, stand alone; the
## read-only ones between them fold into "3 checks", which opens in place.
## The text can be selected; Copy takes all of it.

const LOG_THEME: StringName = &"GitLog"
## How long Copy shows that it copied.
const COPIED_SEC: float = 1.2

## The filter's text, marked in the commands and output (lower case).
var needle: String = "":
	set(value):
		value = value.strip_edges().to_lower()
		if value != needle:
			needle = value
			_fill()

var _id: int = 0
var _run: Dictionary = {}
## The folds of checks that are open, by their first command's index.
var _open: Dictionary[int, bool] = {}

var _icon: TextureRect = TextureRect.new()
var _verb: Label = Label.new()
var _object: Label = Label.new()
var _stop: Button = Button.new()
var _copy: Button = Button.new()
var _facts: Label = Label.new()
var _error: Label = Label.new()
var _text: RichTextLabel = RichTextLabel.new()
var _body: VBoxContainer = VBoxContainer.new()
var _copied: Timer = Timer.new()


func _ready() -> void:
	theme_type_variation = &"GitLogDetails"
	_body.theme_type_variation = &"GitLogDetailsBody"
	var head: HBoxContainer = HBoxContainer.new()
	head.theme_type_variation = &"GitLogDetailsHead"
	_icon.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	_verb.theme_type_variation = &"DimLabel"
	_object.theme_type_variation = &"HomeRowName"
	_object.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_object.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_object.mouse_filter = Control.MOUSE_FILTER_PASS
	_stop.icon = AppTheme.icon(&"Close")
	_stop.pressed.connect(func() -> void: Actions.run_action(&"git_log.stop"))
	_copy.icon = AppTheme.icon(&"ActionCopy")
	_copy.pressed.connect(func() -> void:
		GitLogPage.clipboard.call(Core.git_log_text(_id, "all"))
		show_copied())
	for button: Button in [_stop, _copy]:
		button.theme_type_variation = &"ToolbarButton"
	for part: Control in [_icon, _verb, _object, _stop, _copy]:
		head.add_child(part)
	_facts.theme_type_variation = &"DimLabel"
	_facts.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_facts.mouse_filter = Control.MOUSE_FILTER_PASS
	_error.theme_type_variation = &"GitLogError"
	_error.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_text.theme_type_variation = &"GitLogText"
	_text.selection_enabled = true
	_text.context_menu_enabled = true
	_text.focus_mode = Control.FOCUS_ALL
	_text.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_text.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_text.meta_underlined = false
	_text.meta_clicked.connect(func(meta: Variant) -> void: _toggle(int(meta)))
	for part: Control in [head, _facts, _error, _text]:
		_body.add_child(part)
	add_child(_body)
	_copied.one_shot = true
	_copied.wait_time = COPIED_SEC
	_copied.timeout.connect(func() -> void: _copy.icon = AppTheme.icon(&"ActionCopy"))
	add_child(_copied)
	_fill()


func _notification(what: int) -> void:
	if is_node_ready() and (what == NOTIFICATION_TRANSLATION_CHANGED or what == NOTIFICATION_THEME_CHANGED):
		_fill()


## Shows run `id` (0 for none) from its start, its checks folded.
func show_run(id: int) -> void:
	_id = id
	_open.clear()
	_run = _read()
	_fill()
	_text.scroll_to_line(0)


## Reads the run again (one still running gets commands), keeping the
## scroll and the selection when nothing changed.
func refresh() -> void:
	var now: Dictionary = _read()
	if now == _run:
		return
	if now.is_empty():
		show_run(0)
		return
	_run = now
	var at: float = _text.get_v_scroll_bar().value
	_fill()
	_text.get_v_scroll_bar().set_value.call_deferred(at)


## The run shown (`Core.git_log_run`), or {}.
func run() -> Dictionary:
	return _run


## Opens every fold of checks, or closes them all.
func toggle_checks() -> void:
	var folds: PackedInt32Array = _folds()
	var open: bool = _open.size() < folds.size()
	_open.clear()
	if open:
		for first: int in folds:
			_open[first] = true
	_fill()


## The text shown (for tests and the visual script).
func text() -> String:
	return _text.get_parsed_text()


func title_text() -> String:
	return ("%s %s" % [_verb.text, _object.text]).strip_edges()


func facts_text() -> String:
	return _facts.text


func error_text() -> String:
	return _error.text if _error.visible else ""


func copy_button() -> Button:
	return _copy


func stop_button() -> Button:
	return _stop


## Copy shows a tick for a moment.
func show_copied() -> void:
	_copy.icon = AppTheme.icon(&"StatusSuccess")
	_copied.start()


## The run, with how often it repeated as its row counts it.
func _read() -> Dictionary:
	if _id == 0:
		return {}
	var out: Dictionary = Core.git_log_run(_id)
	var row: int = Core.git_log_row_of(_id)
	if not out.is_empty() and row >= 0:
		for data: Dictionary in Core.git_log_rows(row, 1):
			for key: String in ["count", "first", "last"]:
				out[key] = data[key]
	return out


func _toggle(first: int) -> void:
	if _open.has(first):
		_open.erase(first)
	else:
		_open[first] = true
	var at: float = _text.get_v_scroll_bar().value
	_fill()
	_text.get_v_scroll_bar().set_value.call_deferred(at)


## The index of the first command of each stretch of checks.
func _folds() -> PackedInt32Array:
	var out: PackedInt32Array = PackedInt32Array()
	var commands: Array = _run.get("commands", [])
	for i: int in commands.size():
		if not bool(commands[i]["stands_out"]) and (i == 0 or bool(commands[i - 1]["stands_out"])):
			out.append(i)
	return out


func _fill() -> void:
	if not is_node_ready():
		return
	_body.visible = not _run.is_empty()
	_text.clear()
	if _run.is_empty():
		return
	var state: String = String(_run["state"])
	_icon.visible = GitLogList.STATE_ICONS.has(state)
	if _icon.visible:
		_icon.texture = AppTheme.tintable_icon(GitLogList.STATE_ICONS[state])
		_icon.self_modulate = get_theme_color(StringName(state + "_color"), LOG_THEME)
	_verb.text = JobVerbs.of(String(_run["label"]))
	_verb.visible = not _verb.text.is_empty()
	_object.text = GitLogList.object_text(_run)
	_object.tooltip_text = _object.text
	_stop.visible = bool(_run["can_stop"])
	_stop.tooltip_text = tr("Stop")
	_copy.tooltip_text = tr("Copy commands and output")
	var facts: PackedStringArray = PackedStringArray()
	var started: float = float(_run["started"])
	facts.append("%s %s" % [GitLogList.day_text(floori((started + RelativeDate.local_offset()) / 86400.0)),
			GitLogList.clock_text(started, true)])
	if state == "running":
		facts.append(tr("running"))
	else:
		facts.append(GitLogList.duration_text(int(_run["duration_ms"])))
	if state == "cancelled":
		facts.append(tr("stopped"))
	if int(_run.get("count", 1)) > 1:
		facts.append("%s, %s" % [GitLogList.repeats_text(_run), GitLogList.span_text(_run)])
	facts.append(String(_run["repo"]).get_file())
	_facts.text = " · ".join(facts)
	_facts.tooltip_text = String(_run["repo"])
	_error.text = String(_run["error"])
	_error.visible = not _error.text.is_empty()
	_fill_commands()


func _fill_commands() -> void:
	var commands: Array = _run["commands"]
	var current: PackedStringArray = _run["current"]
	if commands.is_empty() and current.is_empty():
		_text.push_color(get_theme_color(&"muted_color", LOG_THEME))
		_text.add_text(tr("No git command yet") if String(_run["state"]) == "running" else tr("No git commands"))
		_text.pop()
		return
	_text.push_font(AppTheme.mono_font(), get_theme_font_size(&"code_size", LOG_THEME))
	var i: int = 0
	while i < commands.size():
		if i > 0:
			_text.add_text("\n")
		if bool(commands[i]["stands_out"]):
			_add_command(commands[i], false)
			i += 1
			continue
		var end: int = i
		while end < commands.size() and not bool(commands[end]["stands_out"]):
			end += 1
		_add_checks(i, end)
		i = end
	for command: String in current:
		_text.push_color(get_theme_color(&"font_color", LOG_THEME))
		_add_marked("%sgit %s" % ["\n" if i > 0 else "", command])
		_text.pop()
		_text.push_color(get_theme_color(&"dim_color", LOG_THEME))
		_text.add_text("   " + tr("running"))
		_text.pop()
		_text.add_text("\n")
		i += 1
	_text.pop()


## A stretch of read-only commands, `first..end`: one line, then each
## command when open.
func _add_checks(first: int, end: int) -> void:
	var open: bool = _open.has(first)
	var count: int = end - first
	_text.push_color(get_theme_color(&"muted_color", LOG_THEME))
	_text.push_meta(first, RichTextLabel.META_UNDERLINE_ON_HOVER)
	_text.add_text("%s %s" % ["▾" if open else "▸", tr("1 check") if count == 1 else tr("%d checks") % count])
	_text.pop()
	_text.add_text("\n")
	_text.pop()
	if open:
		for i: int in range(first, end):
			_add_command((_run["commands"] as Array)[i], true)


## `git push origin main  1.2 s · exit 1`, then what it printed.
func _add_command(command: Dictionary, quiet: bool) -> void:
	var muted: Color = get_theme_color(&"muted_color", LOG_THEME)
	_text.push_color(muted if quiet else get_theme_color(&"font_color", LOG_THEME))
	_add_marked("%sgit %s" % ["   " if quiet else "", String(command["command"])])
	_text.pop()
	var failed: bool = not String(command["outcome"]) in ["ok", "cancelled"]
	_text.push_color(get_theme_color(&"dim_color", LOG_THEME))
	_text.add_text("   " + GitLogList.duration_text(int(command["duration_ms"])))
	_text.pop()
	# A check answers by its exit code: only a real failure is marked.
	if failed and not quiet and int(command["exit_code"]) >= 0:
		_text.push_color(get_theme_color(&"failed_color", LOG_THEME))
		_text.add_text("   " + tr("exit %d") % int(command["exit_code"]))
		_text.pop()
	_text.add_text("\n")
	var output: String = String(command["output"])
	if not output.is_empty():
		_text.push_color(muted)
		_add_marked(output)
		_text.pop()
		_text.add_text("\n")


## Adds `text`, the filter's text marked in it.
func _add_marked(text_to_add: String) -> void:
	var from: int = 0
	if not needle.is_empty():
		var lower: String = text_to_add.to_lower()
		var at: int = lower.find(needle)
		while at >= 0:
			_text.add_text(text_to_add.substr(from, at - from))
			_text.push_bgcolor(get_theme_color(&"match_color", LOG_THEME))
			_text.add_text(text_to_add.substr(at, needle.length()))
			_text.pop()
			from = at + needle.length()
			at = lower.find(needle, from)
	_text.add_text(text_to_add.substr(from))
