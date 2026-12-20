class_name DisconnectedBar
extends PanelContainer
## The strip of an SSH tab whose host can't be reached (docs/SSH.md): full
## width under the worktree row, "Disconnected from <host> · retrying in N s"
## with Retry (and Trust for an unknown host key). It reads the host's state
## each second while the tab is on an SSH host; polls go on at the
## connection's backoff meanwhile, and the tab keeps what it showed.

## The host answers again: the tab reads everything again.
signal reconnected()
## The host went down or came back (the actions' gate reads `host_down`).
signal changed()

const THEME_TYPE: StringName = &"DisconnectedBar"

## `func() -> RepoSession`: the shown worktree's session (null for none).
var session_source: Callable = Callable()

var _icon: TextureRect = TextureRect.new()
var _text: Label = Label.new()
var _trust: Button = Button.new()
var _retry: Button = Button.new()
var _timer: Timer = Timer.new()
## The host while it can't be reached, else "".
var _down: String = ""
var _state: Dictionary = {}
## The Trust job running, or -1.
var _trust_job: int = -1


func _ready() -> void:
	theme_type_variation = THEME_TYPE
	hide()
	var line: HBoxContainer = HBoxContainer.new()
	_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	line.add_child(_icon)
	_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_text.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_text.mouse_filter = Control.MOUSE_FILTER_PASS
	line.add_child(_text)
	_trust.theme_type_variation = &"ToolbarButton"
	_trust.focus_mode = Control.FOCUS_NONE
	_trust.pressed.connect(_on_trust)
	line.add_child(_trust)
	_retry.theme_type_variation = &"ToolbarButton"
	_retry.focus_mode = Control.FOCUS_NONE
	_retry.pressed.connect(retry)
	line.add_child(_retry)
	add_child(line)
	_timer.wait_time = 1.0
	_timer.timeout.connect(update)
	add_child(_timer)
	Core.repository_job_finished.connect(_on_job_finished)
	_apply_theme()


func _notification(what: int) -> void:
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		_show_state()


## Starts or stops reading the host's state: on an SSH tab only.
func watch(on: bool) -> void:
	if on and _timer.is_stopped():
		_timer.start()
		update()
	elif not on and not _timer.is_stopped():
		_timer.stop()
		_set_down("", {})


## The host while it can't be reached, else "".
func host_down() -> String:
	return _down


## The strip's text, for tests.
func text() -> String:
	return _text.text if visible else ""


## The strip's buttons, for tests and visual scripts.
func buttons() -> Array[Button]:
	return [_trust, _retry]


## Reads the host's state now.
func update() -> void:
	var session: RepoSession = _session()
	if session == null:
		_set_down("", {})
		return
	var state: Dictionary = session.ssh_state()
	var down: bool = String(state.get("state", "")) in ["disconnected", "reconnecting"]
	_set_down(String(state["host"]) if down else "", state)


## Retry: the next request connects at once, and the tab reads again.
func retry() -> void:
	var session: RepoSession = _session()
	if session == null:
		return
	session.retry_ssh()
	session.refresh()


func _session() -> RepoSession:
	return session_source.call() as RepoSession if session_source.is_valid() else null


func _set_down(host: String, state: Dictionary) -> void:
	var was: String = _down
	_down = host
	_state = state
	visible = not host.is_empty()
	if visible:
		_show_state()
	if was != host:
		changed.emit()
		if not was.is_empty() and host.is_empty():
			reconnected.emit()


func _show_state() -> void:
	var error: Dictionary = _state.get("error", {})
	var kind: String = String(error.get("class", ""))
	var head: String = tr("Disconnected from %s") % _down if kind.is_empty() or kind == "unreachable" \
			else "%s · %s" % [tr("Disconnected from %s") % _down, HostChip.error_text(error)]
	var wait: int = ceili(float(_state.get("retry_in", 0.0)))
	_text.text = head + (" · " + tr("retrying in %d s") % wait if wait > 0 else "")
	_text.tooltip_text = HostChip.error_tooltip(error)
	_trust.visible = kind == "unknown_host_key"
	_trust.text = tr("Trust")
	_retry.text = tr("Retry")


func _on_trust() -> void:
	var error: Dictionary = _state.get("error", {})
	_trust_job = Core.trust_ssh_host(String(_state.get("host", "")), String(error.get("fingerprint", "")))


func _on_job_finished(job: int, _path: String, _label: String, _ok: bool, _error: Dictionary) -> void:
	if job == _trust_job:
		_trust_job = -1
		retry()


func _apply_theme() -> void:
	var side: float = float(get_theme_constant(&"icon_size", &"Home"))
	_icon.custom_minimum_size = Vector2(side, side)
	_icon.texture = AppTheme.tinted_icon(&"Disconnected", get_theme_color(&"icon_color", THEME_TYPE))
