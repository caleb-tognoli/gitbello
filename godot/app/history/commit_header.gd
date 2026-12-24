class_name CommitHeader
extends PanelContainer
## A commit's details above its files (shared with Compare and
## File history): the summary, the people (a card each with avatar, name and
## email for the author, every co-author and a different committer), date,
## hash, a merge's parents, the commit's refs as chips and the full message.
## Fill it with `show_info` from a `commit_info`-shaped dictionary.
## The message's text shows its paragraphs and bullets, then its trailers
## (bar the co-authors, shown as people) in a muted block. A message taller
## than the split above the files leaves it is cut: its last whole line ends
## in "…" and a "+N lines" chip. A click on the chip grows the split to fit;
## a message still too tall then scrolls, as does a cut one under the wheel,
## until another commit shows.
## Where `edit_check` allows (History, unpushed commits), a click on the
## summary or the message edits them in place: Enter (Ctrl+Enter in the
## message) asks to reword (`reword_requested`), Escape cancels.
## Web addresses, issue and request references and commit hashes in the
## summary and the message are links (`RepoSession.message_links`): a click
## opens the page or asks for the commit (`commit_link_clicked`), before any
## edit; right-click adds Open link and Copy link to the text's menu.

## The theme type its sizes and tints come from.
const THEME_TYPE: StringName = &"CommitDetails"
## Refs shown by name; more fold into counted chips (`_show_refs`).
const MAX_REF_CHIPS: int = 6
## Lines of message the "+N lines" chip (and an edit) fits the split to,
## at most.
const FIT_LINES: int = 12
## Lines a step of the wheel scrolls a message by, at most.
const WHEEL_LINES: float = 3.0
## How much of a font's ascent its capitals take.
const CAPITALS: float = 0.67

## A merge's parent link was clicked: show commit `oid` (from `source`).
signal parent_requested(source: String, oid: String, origin: LinkButton)
## A ref chip was clicked: show the menu of `label` (`RefChip.ref_target`)
## at `at_position` (screen), over the popup `over` (or null).
signal label_menu_requested(label: Dictionary, at_position: Vector2, over: Window)
## The message body appeared or went (the owner can collapse its split).
signal body_shown(shown: bool)
## An inline edit asks to reword commit `oid` with this message; `then`
## (`func(ok: bool)`, maybe invalid) runs once the reword finishes.
signal reword_requested(oid: String, summary: String, body: String, then: Callable)
## An inline edit started or ended.
signal editing_changed(editing: bool)
## A commit hash in the summary or the message was clicked: show `oid`.
signal commit_link_clicked(oid: String)

## Formats unix times (the commit list's local-time format).
var date_format: Callable = Callable()
## The action the copy button runs.
var copy_action: StringName = &"commit.copy_hash"
## Shows a merge's parents as links (History, which can go to them).
var links_parents: bool = true
## Asks for the people's profile pictures (set by the owner).
var session: RepoSession = null
## Returns whether the commit shown can be reworded in place (a click on
## its summary or message starts an edit); invalid: never.
var edit_check: Callable = Callable()

## Text marked in the summary and the message (History's search; any
## case), or "".
var highlight: String = "":
	set(value):
		if highlight == value:
			return
		highlight = value
		if is_node_ready():
			_show_texts()

var _parent_links: Array[LinkButton] = []
var _shown_oid: String = ""
var _summary_text: String = ""
## The message after the summary, as written.
var _body_text: String = ""
## The message as drawn: its text (bullets as "•") and its trailers, one
## `key value` line each.
var _shown_body: String = ""
## What each line of `_shown_body` is (`_LINE_*`), its indent (bullets) and,
## for trailers, the key's length.
var _line_kinds: PackedInt32Array = PackedInt32Array()
var _line_indents: PackedInt32Array = PackedInt32Array()
var _line_keys: PackedInt32Array = PackedInt32Array()
## The "…" and the "+N lines" chip over a cut message, after its last shown
## character (made in `_ready`, like the fields, so a header never in the
## tree leaks none of them).
var _cut_dots: Label = null
var _cut_more: Button = null
## A message too tall for its place scrolls instead of being cut (the chip
## was clicked or the wheel turned), until another commit shows or it fits.
var _scrolls: bool = false
## The message's lines are laid out again at the same size (`_set_scroll`).
var _laying_out: bool = false
## The inline edit's fields, the commit it edits, and the split's offset
## before an edit grew it (-1: it did not).
var _summary_edit: TextEdit = null
var _body_edit: TextEdit = null
var _editing: bool = false
var _edit_oid: String = ""
var _grown_from: int = -1
## The summary or message under the mouse while it can be edited.
var _hovered: Control = null
## The message's hashes that name commits (`linked_commits` of the info).
var _linked_commits: Dictionary = {}
## The links of the summary and of `_shown_body`, as
## `RepoSession.message_links` gives them.
var _summary_links: Array[Dictionary] = []
var _body_links: Array[Dictionary] = []
## The link under the mouse in the summary or the message ({}: none), and
## the one a right-click's menu acts on.
var _hovered_link: Dictionary = {}
var _menu_link: Dictionary = {}

const _LINE_TEXT: int = 0
const _LINE_BULLET: int = 1
const _LINE_BLANK: int = 2
const _LINE_TRAILER: int = 3
## The text menu's items for a link (past its own `MENU_*` ids).
const _MENU_OPEN_LINK: int = 100
const _MENU_COPY_LINK: int = 101
static var _bullet: RegEx = RegEx.create_from_string("^(\\s*)[-*] ")

@onready var _summary: RichTextLabel = %Summary
@onready var _who: Control = %Who
@onready var _ids: Control = %Ids
@onready var _date: Label = %DateLabel
@onready var _hash: Label = %HashLabel
@onready var _copy_hash: Button = %CopyHash
@onready var _parents: Control = %Parents
@onready var _refs: HFlowContainer = %Refs
@onready var _body_separator: Control = %BodySeparator
@onready var _body: RichTextLabel = %Body
## Above the summary while two commits are selected.
var _pair_button: Button = Button.new()
## The refs of a counted chip; made in `_ready` so a header never in the
## tree does not leak it.
var _refs_popover: RefsPopover = null


func _ready() -> void:
	_refs_popover = RefsPopover.new()
	add_child(_refs_popover)
	_refs_popover.menu_requested.connect(label_menu_requested.emit)
	_copy_hash.pressed.connect(func() -> void: Actions.run_action(copy_action, _copy_hash))
	_copy_hash.tooltip_text = tr("Copy hash")
	_pair_button.text = "Compare commits"
	_pair_button.theme_type_variation = &"ToolbarButton"
	_pair_button.focus_mode = Control.FOCUS_NONE
	_pair_button.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	_pair_button.hide()
	_pair_button.pressed.connect(func() -> void: Actions.run_action(&"history.compare_selected", _pair_button))
	_summary.get_parent().add_child(_pair_button)
	_summary.get_parent().move_child(_pair_button, 0)
	(_hash.get_parent() as Container).sort_children.connect(func() -> void: _align_baseline(_hash))
	(_parents as Container).sort_children.connect(func() -> void:
		for link: LinkButton in _parent_links:
			_align_baseline(link))
	_build_cut()
	_build_edits()
	for label: RichTextLabel in [_summary, _body]:
		label.gui_input.connect(_on_text_input.bind(label))
		label.mouse_entered.connect(_on_text_hover.bind(label, true))
		label.mouse_exited.connect(_on_text_hover.bind(label, false))
		label.meta_hover_started.connect(_on_link_hover.bind(true))
		label.meta_hover_ended.connect(_on_link_hover.bind(false))
		label.meta_clicked.connect(_on_link_clicked)
		label.get_menu().id_pressed.connect(_on_text_menu)
	_body.resized.connect(func() -> void:
		if not _laying_out:
			_update_cut.call_deferred())
	_apply_theme()
	show_text("")


func _notification(what: int) -> void:
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		_copy_hash.tooltip_text = tr("Copy hash")
		_cut_more.tooltip_text = tr("Show message")
		_update_cut()


func _draw() -> void:
	# The outline that says a click edits (under the text, around it).
	if _hovered != null and _hovered.visible and not _editing:
		var box: StyleBox = get_theme_stylebox(&"edit_hover", THEME_TYPE)
		draw_style_box(box, Rect2(_hovered.global_position - global_position, _hovered.size))


## Shows `text` in place of a commit (or nothing).
func show_text(text: String) -> void:
	end_edit()
	_shown_oid = ""
	_scrolls = false
	_clear_parents()
	_summary_text = text
	_linked_commits = {}
	_who.hide()
	_ids.hide()
	_show_body("")


## Shows a commit: `info` as `RepoSession.commit_info()` gives it.
func show_info(info: Dictionary) -> void:
	_summary_text = String(info["summary"])
	_linked_commits = info.get("linked_commits", {})
	_show_people(info)
	_date.text = date_format.call(int(info["time"])) if date_format.is_valid() else str(info["time"])
	_date.tooltip_text = tr("Author date")
	var oid: String = String(info["oid"])
	if _editing and oid != _edit_oid:
		end_edit()
	if oid != _shown_oid:
		_scrolls = false
	_shown_oid = oid
	_hash.text = ShortHash.of(oid)
	_hash.tooltip_text = oid
	_show_parents(oid, info["parents"] if links_parents else PackedStringArray())
	_show_refs(info.get("refs", []))
	_who.show()
	_ids.show()
	_show_body(String(info["body"]).strip_edges(), String(info.get("body_text", info["body"])).strip_edges(),
			info.get("trailers", []))


## The commit shown, or "".
func commit_oid() -> String:
	return _shown_oid


func summary_text() -> String:
	return _summary_text


## The message after the summary, as written.
func body_text() -> String:
	return _body_text


## The message as drawn: its text, then its trailers (`key value` lines).
func shown_body() -> String:
	return _shown_body


## The links of the summary and of the message as drawn
## (`RepoSession.message_links`: `start`, `end`, `kind`, `target`).
func summary_links() -> Array[Dictionary]:
	return _summary_links


func body_links() -> Array[Dictionary]:
	return _body_links


## Does what a click on `link` (one of those) does: opens its page, or asks
## for its commit.
func open_link(link: Dictionary) -> void:
	if String(link.get("kind", "")) == "commit":
		commit_link_clicked.emit(String(link["target"]))
	else:
		RepoOps.open_url.call(String(link["target"]))


## The text a link copies: its address, or its commit's full hash.
static func link_text(link: Dictionary) -> String:
	return String(link.get("target", ""))


## The `highlight` spans of the message as drawn ([start, end) in
## `shown_body()`), for tests.
func body_marks() -> Array[Vector2i]:
	return CommitHeader.spans(_shown_body, highlight)


## Whether the message is cut, its "+N lines" chip shown.
func is_cut() -> bool:
	return _cut_more != null and _cut_more.visible


## The part of a cut message that shows, with its "…" (for tests).
func cut_text() -> String:
	return _drawn_body().left(_body.visible_characters) + _cut_dots.text


## The "+N lines" chip of a cut message.
func more_button() -> Button:
	return _cut_more


## Grows the split above the files (the header's parent) until the message
## fits, up to `FIT_LINES` lines, and saves that height (as a drag does).
## What still does not fit scrolls.
func fit_body() -> void:
	var split: SplitContainer = get_parent() as SplitContainer
	if split == null or _shown_body.is_empty():
		return
	var line: float = _body_line_height()
	var want: float = minf(_body.get_content_height(), FIT_LINES * line)
	split.split_offset = int(ceilf(size.y + want - _body.size.y))
	split.clamp_split_offset()
	split.drag_ended.emit()
	_scroll_body()


## What autoscroll (`AutoScroll`) moves from anywhere over the details: the
## message, a cut one too.
func scroll_axes() -> Vector2i:
	return Vector2i(0, 1 if is_cut() or _scrolls else 0)


func scroll_by(delta: Vector2) -> void:
	if is_cut() and delta.y > 0.0:
		_scroll_body()
	if _scrolls:
		_body.get_v_scroll_bar().value += delta.y


# --- Inline reword ------------------------------------------------------------

## Whether the summary and message are being edited in place.
func is_editing() -> bool:
	return _editing


## Whether an inline edit changed the summary or message.
func is_dirty() -> bool:
	return _editing and (_summary_edit.text != _summary_text or _body_edit.text != _body_text)


## The commit an inline edit rewords, or "".
func edit_oid() -> String:
	return _edit_oid if _editing else ""


## The summary and message as shown (tests and screenshots).
func summary_label() -> RichTextLabel:
	return _summary


func body_label() -> RichTextLabel:
	return _body


## The inline edit's summary and message fields (tests and screenshots).
func summary_edit() -> TextEdit:
	return _summary_edit


func body_edit() -> TextEdit:
	return _body_edit


## Whether a click on the summary or message edits them now.
func can_edit() -> bool:
	return not _shown_oid.is_empty() and edit_check.is_valid() and bool(edit_check.call())


## Edits the summary and message in place, the caret in `target` (the
## summary or message label, or their field) at `at` (local to it; the end
## when negative).
func begin_edit(target: Control = null, at: Vector2 = Vector2(-1, -1)) -> void:
	if not _editing:
		if not can_edit():
			return
		_editing = true
		_edit_oid = _shown_oid
		_summary_edit.text = _summary_text
		_body_edit.text = _body_text
		_summary_edit.placeholder_text = ""
		_hovered = null
		queue_redraw()
		_summary.hide()
		_summary_edit.show()
		_show_body_edit(not _body_text.is_empty())
		editing_changed.emit(true)
	var field: TextEdit = _body_edit if target in [_body, _body_edit] and _body_edit.visible else _summary_edit
	field.grab_focus()
	_place_caret.call_deferred(field, at)


## Leaves the inline edit without rewording.
func end_edit() -> void:
	if not _editing:
		return
	_editing = false
	_edit_oid = ""
	_summary_edit.hide()
	_body_edit.hide()
	_summary.show()
	_show_texts()
	_body.visible = not _shown_body.is_empty()
	_body_separator.visible = _body.visible
	var split: SplitContainer = get_parent() as SplitContainer
	if _grown_from >= 0 and split != null:
		split.split_offset = _grown_from
		split.clamp_split_offset()
	_grown_from = -1
	body_shown.emit(_body.visible)
	_update_cut.call_deferred()
	editing_changed.emit(false)


## Asks to reword with the edited summary and message: an empty summary is
## refused (the edit stays), an unchanged message just ends the edit.
## `then(ok)` runs once the reword finishes (at once without one).
func submit_edit(then: Callable = Callable()) -> void:
	if not _editing:
		if then.is_valid():
			then.call(true)
		return
	var summary: String = _summary_edit.text.strip_edges()
	if summary.is_empty():
		_summary_edit.text = ""
		_summary_edit.placeholder_text = tr("Enter a summary.")
		_summary_edit.grab_focus()
		if then.is_valid():
			then.call(false)
		return
	var body: String = _body_edit.text.strip_edges(false, true)
	var oid: String = _edit_oid
	var changed: bool = summary != _summary_text or body != _body_text
	end_edit()
	if changed:
		reword_requested.emit(oid, summary, body, then)
	elif then.is_valid():
		then.call(true)


func _build_edits() -> void:
	_summary_edit = TextEdit.new()
	_body_edit = TextEdit.new()
	var info: Control = _summary.get_parent()
	for field: TextEdit in [_summary_edit, _body_edit]:
		field.wrap_mode = TextEdit.LINE_WRAPPING_BOUNDARY
		field.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		field.context_menu_enabled = true
		field.hide()
		field.gui_input.connect(_on_edit_key.bind(field))
		info.add_child(field)
	_summary_edit.theme_type_variation = &"DetailsSummaryEdit"
	_summary_edit.scroll_fit_content_height = true
	_summary_edit.text_changed.connect(_on_summary_typed)
	info.move_child(_summary_edit, _summary.get_index() + 1)
	_body_edit.theme_type_variation = &"DetailsBodyEdit"
	_body_edit.size_flags_vertical = Control.SIZE_EXPAND_FILL
	info.move_child(_body_edit, _body.get_index() + 1)


## Shows the message's field (`shown`) in place of the message,
## growing the split while it is too short to type in.
func _show_body_edit(shown: bool) -> void:
	_body_edit.visible = shown
	_body.hide()
	_body_separator.visible = shown
	if shown:
		body_shown.emit(true)
		_grow_for_edit.call_deferred()


func _grow_for_edit() -> void:
	var split: SplitContainer = get_parent() as SplitContainer
	if not _editing or not _body_edit.visible or split == null:
		return
	var line: float = _body_line_height()
	var lines: int = clampi(_body_edit.get_line_count() + 1, 4, FIT_LINES)
	var short: float = lines * line - _body_edit.size.y
	if short > 0.0:
		if _grown_from < 0:
			_grown_from = split.split_offset
		split.split_offset = int(ceilf(size.y + short))
		split.clamp_split_offset()


func _place_caret(field: TextEdit, at: Vector2) -> void:
	if not field.visible:
		return
	if at.x < 0.0:
		field.set_caret_line(field.get_line_count() - 1)
		field.set_caret_column(field.get_line(field.get_line_count() - 1).length())
		return
	var spot: Vector2i = field.get_line_column_at_pos(Vector2i(at), false)
	if spot.y >= 0:
		field.set_caret_line(spot.y)
		field.set_caret_column(maxi(spot.x, 0))


## A summary is one line: pasted line breaks become spaces.
func _on_summary_typed() -> void:
	if not _summary_edit.text.contains("\n"):
		return
	var column: int = _summary_edit.get_caret_column()
	_summary_edit.text = _summary_edit.text.replace("\r", "").replace("\n", " ")
	_summary_edit.set_caret_column(column)


func _on_edit_key(event: InputEvent, field: TextEdit) -> void:
	var key: InputEventKey = event as InputEventKey
	if key == null or not key.pressed:
		return
	var enter: bool = key.keycode in [KEY_ENTER, KEY_KP_ENTER]
	var command: bool = key.is_command_or_control_pressed()
	if key.keycode == KEY_ESCAPE:
		end_edit()
	elif enter and (command or (field == _summary_edit and not key.shift_pressed)):
		submit_edit()
	elif field == _summary_edit and ((enter and key.shift_pressed) or (key.keycode == KEY_DOWN and _at_end(field))):
		if not _body_edit.visible:
			_show_body_edit(true)
		_body_edit.grab_focus()
		_place_caret.call_deferred(_body_edit, Vector2(0, 0))
	elif field == _body_edit and key.keycode == KEY_UP and _at_start(field):
		_summary_edit.grab_focus()
		_place_caret.call_deferred(_summary_edit, Vector2(-1, -1))
	else:
		return
	field.accept_event()


static func _at_end(field: TextEdit) -> bool:
	var line: int = field.get_caret_line()
	return line == field.get_line_count() - 1 and field.get_caret_wrap_index() == field.get_line_wrap_count(line)


static func _at_start(field: TextEdit) -> bool:
	return field.get_caret_line() == 0 and field.get_caret_wrap_index() == 0


func _on_text_input(event: InputEvent, label: RichTextLabel) -> void:
	if label == _body and _on_wheel(event):
		_body.accept_event()
		return
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click == null or not click.pressed:
		return
	if click.button_index == MOUSE_BUTTON_RIGHT:
		_prepare_text_menu(label)
		return
	if click.button_index != MOUSE_BUTTON_LEFT or _editing:
		return
	# A link wins over an edit: the label's own click opens it.
	if not can_edit() or not _hovered_link.is_empty():
		return
	label.accept_event()
	begin_edit(label, click.position)


func _on_link_hover(meta: Variant, inside: bool) -> void:
	var link: Dictionary = meta as Dictionary if meta is Dictionary else {}
	if inside:
		_hovered_link = link
	elif _hovered_link == link:
		_hovered_link = {}


func _on_link_clicked(meta: Variant) -> void:
	if meta is Dictionary and not _editing:
		open_link(meta as Dictionary)


## Puts Open link and Copy link at the top of `label`'s menu while the
## right-click is on a link, and takes them away otherwise.
func _prepare_text_menu(label: RichTextLabel) -> void:
	var menu: PopupMenu = label.get_menu()
	if menu.get_item_index(_MENU_OPEN_LINK) == 0:
		for _i: int in 3:  # Open, Copy and their separator.
			menu.remove_item(0)
	_menu_link = _hovered_link
	if _menu_link.is_empty():
		return
	var open_text: String = tr("Show commit") if String(_menu_link.get("kind", "")) == "commit" else tr("Open link")
	menu.add_item(open_text, _MENU_OPEN_LINK)
	menu.add_item(tr("Copy link") if String(_menu_link.get("kind", "")) != "commit" else tr("Copy hash"),
			_MENU_COPY_LINK)
	menu.add_separator()
	for index: int in 3:
		menu.set_item_index(menu.get_item_count() - 3 + index, index)


func _on_text_menu(id: int) -> void:
	if _menu_link.is_empty():
		return
	if id == _MENU_OPEN_LINK:
		open_link(_menu_link)
	elif id == _MENU_COPY_LINK:
		DisplayServer.clipboard_set(CommitHeader.link_text(_menu_link))


func _on_text_hover(label: RichTextLabel, inside: bool) -> void:
	if not inside:
		_hovered_link = {}
	var hovered: Control = label if inside and not _editing and can_edit() else null
	if inside or _hovered == label:
		_hovered = hovered
		queue_redraw()


# --- The message and its cut ------------------------------------------------------

func _build_cut() -> void:
	_cut_dots = Label.new()
	_cut_dots.theme_type_variation = &"CommitBodyDots"
	_cut_dots.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_cut_dots.hide()
	_cut_more = Button.new()
	_cut_more.theme_type_variation = &"CountBadgeButton"
	_cut_more.focus_mode = Control.FOCUS_NONE
	_cut_more.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_cut_more.tooltip_text = tr("Show message")
	_cut_more.hide()
	_cut_more.pressed.connect(fit_body)
	_body.add_child(_cut_dots)
	_body.add_child(_cut_more)
	# Hiding the characters past the cut leaves the lines as they are.
	_body.visible_characters_behavior = TextServer.VC_CHARS_AFTER_SHAPING


func _body_line_height() -> float:
	var font: Font = _body.get_theme_font(&"normal_font")
	return font.get_height(_body.get_theme_font_size(&"normal_font_size")) \
			+ _body.get_theme_constant(&"line_separation")


## Scrolls the message by the wheel or two fingers on a trackpad, a cut one
## from its start; false when `event` is neither. A label's own step is a
## part of its height: a few pixels in a short one.
func _on_wheel(event: InputEvent) -> bool:
	var lines: float = 0.0
	var button: InputEventMouseButton = event as InputEventMouseButton
	var pan: InputEventPanGesture = event as InputEventPanGesture
	if pan != null:
		lines = pan.delta.y
	elif button != null and button.pressed and not button.ctrl_pressed and not button.shift_pressed \
			and button.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
		var room: float = floorf(_body.size.y / _body_line_height())
		lines = clampf(room - 1.0, 1.0, WHEEL_LINES) * (button.factor if button.factor > 0.0 else 1.0)
		if button.button_index == MOUSE_BUTTON_WHEEL_UP:
			lines = -lines
	if lines == 0.0 or not (_scrolls or is_cut()):
		return false
	if lines > 0.0 and is_cut():
		_scroll_body()
	if _scrolls:
		_body.get_v_scroll_bar().value += lines * _body_line_height()
	return true


## Shows the whole message in a scroll in place of its cut.
func _scroll_body() -> void:
	_scrolls = true
	_update_cut()


## `_shown_body` as the label counts its characters: a blank line holds one
## (`_draw_body`).
func _drawn_body() -> String:
	var lines: PackedStringArray = _shown_body.split("\n")
	for i: int in lines.size():
		if _line_kinds[i] == _LINE_BLANK:
			lines[i] = "\u200b"
	return "\n".join(lines)


## Cuts a message taller than its place after its last whole line (not a
## blank one), which gives up its end to the "…" and the chip; the chip
## counts the lines below as drawn, without the blank ones.
func _update_cut() -> void:
	if _cut_more == null:
		return
	# Never less than a line, so there is always one to cut.
	_body.custom_minimum_size.y = ceilf(_body_line_height())
	if _editing or _shown_body.is_empty() or not _body.is_visible_in_tree():
		_end_cut()
		return
	# Measured without the scroll bar, which would take its width from the
	# lines.
	var scrolled: float = _body.get_v_scroll_bar().value
	_set_scroll(false)
	var gap: float = float(_body.get_theme_constant(&"line_separation"))
	var room: float = _body.size.y + gap
	if float(_body.get_content_height()) <= room:
		_scrolls = false
	if _scrolls or float(_body.get_content_height()) <= room:
		_end_cut()
		_set_scroll(_scrolls)
		_body.get_v_scroll_bar().value = scrolled if _scrolls else 0.0
		return
	var count: int = _body.get_line_count()
	var last: int = clampi(floori(room / _body_line_height()), 1, count) - 1
	while last + 1 < count and _body.get_line_offset(last + 1) + _body.get_line_height(last + 1) <= room:
		last += 1
	while last > 0 and _body.get_line_offset(last) + _body.get_line_height(last) > room:
		last -= 1
	while last > 0 and _line_kinds[_body.get_character_paragraph(_body.get_line_range(last).x)] == _LINE_BLANK:
		last -= 1
	var span: Vector2i = _body.get_line_range(last)
	var paragraph: int = _body.get_character_paragraph(span.x)
	var left_out: int = count - last - 1
	for i: int in range(paragraph + 1, _line_kinds.size()):
		if _line_kinds[i] == _LINE_BLANK:
			left_out -= 1
	_cut_more.text = tr("+%d lines") % left_out if left_out != 1 else tr("+1 line")
	_cut_more.size = _cut_more.get_combined_minimum_size()
	_place_cut(last, span, paragraph)


## Turns the label's scrolling on or off, and lays its lines out again beside
## its scroll bar (or without it), which the label leaves to its next resize.
func _set_scroll(on: bool) -> void:
	if _body.scroll_active == on:
		return
	_body.scroll_active = on
	# The notification says `resized` too, which is not a new size here.
	_laying_out = true
	_body.notification(NOTIFICATION_RESIZED)
	_laying_out = false
	_body.get_content_height()


## Ends line `line` (the characters `span`, of `paragraph`) with the "…" and
## the chip, leaving out the characters they need the room of.
func _place_cut(line: int, span: Vector2i, paragraph: int) -> void:
	var trailer: bool = _line_kinds[paragraph] == _LINE_TRAILER
	var font: Font = _body.get_theme_font(&"normal_font")
	var font_size: int = _body.get_theme_font_size(&"normal_font_size") - (1 if trailer else 0)
	var width: Callable = func(part: String) -> float:
		return font.get_string_size(part, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
	var text: String = _drawn_body().substr(span.x, span.y - span.x).strip_edges(false)
	# As `RichTextLabel` indents a bullet.
	var left: float = float(_line_indents[paragraph] * _body.tab_size) \
			* font.get_char_size(" ".unicode_at(0), _body.get_theme_font_size(&"normal_font_size")).x
	var space: float = float(_body.get_theme_constant(&"cut_gap"))
	var room: float = _body.size.x - left - space - _cut_more.size.x
	_cut_dots.text = " …"
	if width.call(text + _cut_dots.text) > room:
		_cut_dots.text = "…"
		var low: int = 0
		var high: int = text.length()
		while low < high:
			var middle: int = ceili((low + high) / 2.0)
			if width.call(text.left(middle) + "…") <= room:
				low = middle
			else:
				high = middle - 1
		text = text.left(low).strip_edges(false)
	_body.visible_characters = span.x + text.length()
	_cut_dots.add_theme_font_size_override(&"font_size", font_size)
	_cut_dots.add_theme_color_override(&"font_color", get_theme_color(&"trailer_color", THEME_TYPE) if trailer
			else _body.get_theme_color(&"default_color"))
	var top: float = _body.get_line_offset(line)
	_cut_dots.position = Vector2(left + float(width.call(text)), top)
	_cut_dots.size = _cut_dots.get_combined_minimum_size()
	# Level with the line's capitals, not with its box.
	var capitals: float = top + font.get_ascent(font_size) * (1.0 - CAPITALS / 2.0)
	_cut_more.position = Vector2(left + float(width.call(text + _cut_dots.text)) + space,
			roundf(capitals - _cut_more.size.y / 2.0))
	_cut_dots.show()
	_cut_more.show()


func _end_cut() -> void:
	_cut_dots.hide()
	_cut_more.hide()
	_body.visible_characters = -1


func has_body() -> bool:
	return _body.visible


## Shows "Compare commits" while two commits are selected.
func show_pair_action(shown: bool) -> void:
	_pair_button.icon = Actions.icon(&"history.compare_selected")
	_pair_button.visible = shown


func pair_button() -> Button:
	return _pair_button


## The merge's parents row (screenshots).
func parents_group() -> Control:
	return _parents


func parent_links() -> Array[LinkButton]:
	return _parent_links.duplicate()


## The people's cards: `{name, email, role}` with role "", "co-author" or
## "committer", for tests.
func people() -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	for card: Node in _who.get_children():
		out.append(card.get_meta(&"person"))
	return out


## The ref chips shown, for tests.
func ref_chips() -> Array[RefChip]:
	var out: Array[RefChip] = []
	for chip: Node in _refs.get_children():
		out.append(chip as RefChip)
	return out


## Hashes are monospace beside sans text. Boxes centre each control, and the
## fonts split their height differently between ascent and descent, so the
## hashes would sit off the date's and labels' baseline; move them onto it
## (runs after each sort, as the box resets positions).
func _align_baseline(control: Control) -> void:
	if control.get_parent() == null:
		return
	control.position.y += roundf((_baseline_lift(_date) - _baseline_lift(control)) / 2.0)


## How far above its centre a centred control's baseline is, times two.
func _baseline_lift(control: Control) -> float:
	var font: Font = control.get_theme_font(&"font")
	var font_size: int = control.get_theme_font_size(&"font_size")
	return font.get_ascent(font_size) - font.get_descent(font_size)


## A card per person: the author, each co-author, and the committer when
## they are someone else.
func _show_people(info: Dictionary) -> void:
	for card: Node in _who.get_children():
		_who.remove_child(card)
		card.queue_free()
	var author: String = String(info["author"])
	var email: String = String(info["email"])
	_who.add_child(_person_card(author, email, ""))
	for person: Dictionary in info.get("coauthors", []):
		_who.add_child(_person_card(String(person["name"]), String(person["email"]), "co-author"))
	var committer: String = String(info.get("committer", ""))
	var committer_email: String = String(info.get("committer_email", ""))
	if committer != author or committer_email.to_lower() != email.to_lower():
		var card: Control = _person_card(committer, committer_email, "committer")
		var when: int = int(info.get("commit_time", 0))
		if when > 0 and date_format.is_valid():
			card.tooltip_text += "\n" + String(date_format.call(when))
		_who.add_child(card)


func _person_card(person: String, email: String, role: String) -> Control:
	var card: HBoxContainer = HBoxContainer.new()
	card.theme_type_variation = &"DetailsPerson"
	card.mouse_filter = Control.MOUSE_FILTER_PASS
	card.set_meta(&"person", {"name": person, "email": email, "role": role})
	card.tooltip_text = CommitList.identity_text(person, email)
	var avatar: AvatarView = AvatarView.new(person, email, float(get_theme_constant(&"avatar_size", THEME_TYPE)))
	avatar.session = session
	avatar.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	card.add_child(avatar)
	var lines: VBoxContainer = VBoxContainer.new()
	lines.theme_type_variation = &"DetailsPersonLines"
	lines.mouse_filter = Control.MOUSE_FILTER_IGNORE
	lines.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	card.add_child(lines)
	var top: HBoxContainer = HBoxContainer.new()
	top.theme_type_variation = &"DetailsGroup"
	top.mouse_filter = Control.MOUSE_FILTER_IGNORE
	lines.add_child(top)
	top.add_child(_card_label(person if not person.is_empty() else email, &"DetailsName"))
	if not role.is_empty():
		top.add_child(_card_label(tr("Co-author") if role == "co-author" else tr("Committer"), &"DetailsRole"))
	if not person.is_empty() and not email.is_empty():
		lines.add_child(_card_label(email, &"DetailsMeta"))
	return card


func _card_label(text: String, variation: StringName) -> Label:
	var label: Label = Label.new()
	label.text = text
	label.theme_type_variation = variation
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return label


## A chip per ref of the commit, after its hashes; a click opens its menu.
## Past `MAX_REF_CHIPS` refs they fold as in History's rows
## (`RefChip.summarize`): a counted chip opens the popover of its refs.
func _show_refs(refs: Array) -> void:
	for chip: Node in _refs.get_children():
		_refs.remove_child(chip)
		chip.queue_free()
	var items: Array[Dictionary] = []
	if refs.size() > MAX_REF_CHIPS:
		items = RefChip.summarize(refs)
	else:
		for ref_label: Dictionary in refs:
			items.append({"label": ref_label})
	for item: Dictionary in items:
		var chip: RefChip = RefChip.new()
		if item.has("labels"):
			chip.labels = item["labels"]
		else:
			chip.label = item["label"]
		chip.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		chip.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		chip.gui_input.connect(func(event: InputEvent) -> void:
			var mouse: InputEventMouseButton = event as InputEventMouseButton
			if mouse != null and mouse.pressed and mouse.button_index in [MOUSE_BUTTON_LEFT, MOUSE_BUTTON_RIGHT]:
				chip.accept_event()
				var under: Vector2 = chip.get_screen_transform() * Vector2(0.0, chip.size.y)
				if item.has("labels"):
					_refs_popover.open_at(item["labels"], under, highlight)
				else:
					label_menu_requested.emit(RefChip.ref_target(item["label"]), under, null))
		chip.highlight = highlight
		_refs.add_child(chip)
	_refs.visible = not refs.is_empty()


## The popover of a counted ref chip's refs.
func refs_popover() -> RefsPopover:
	return _refs_popover


func _clear_parents() -> void:
	for child: Node in _parents.get_children():
		_parents.remove_child(child)
		child.queue_free()
	_parent_links.clear()
	_parents.hide()


## Only merges show their parents: "Merges 5346dbe → 748e3dc", the parents
## it brings in, an arrow, and the one they were merged into (the first).
## Each hash is a link to that commit; `parent_links()` keeps Git's order.
func _show_parents(oid: String, parents: PackedStringArray) -> void:
	_clear_parents()
	if parents.size() < 2:
		return
	for index: int in parents.size():
		var parent: String = parents[index]
		var link: LinkButton = LinkButton.new()
		link.text = ShortHash.of(parent)
		link.tooltip_text = tr("Go to parent %d") % (index + 1) + "\n" + parent
		link.theme_type_variation = &"DetailsParentLink"
		link.underline = LinkButton.UNDERLINE_MODE_ON_HOVER
		link.focus_mode = Control.FOCUS_ALL
		link.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		link.pressed.connect(_request_parent.bind(oid, parent, link))
		_parent_links.append(link)
	_parents.add_child(_card_label(tr("Merges"), &"DetailsMeta"))
	for index: int in range(1, _parent_links.size()):
		_parents.add_child(_parent_links[index])
	_parents.add_child(_card_label("→", &"DetailsMeta"))
	_parents.add_child(_parent_links[0])
	_parents.show()


func _request_parent(source: String, oid: String, origin: LinkButton) -> void:
	if _shown_oid == source and _parent_links.has(origin):
		parent_requested.emit(source, oid, origin)


## Shows the message: `raw` as written, `text` without its trailer block
## and `trailers` (`[{key, value}]`, co-authors left out).
func _show_body(raw: String, text: String = raw, trailers: Array = []) -> void:
	_body_text = raw
	_build_shown(text, trailers)
	_show_texts()
	_body.scroll_to_line(0)
	if _editing:
		return
	_body.visible = not _shown_body.is_empty()
	_body_separator.visible = _body.visible
	body_shown.emit(_body.visible)
	_update_cut.call_deferred()


## `_shown_body` and its line kinds from the message's text and trailers.
func _build_shown(text: String, trailers: Array) -> void:
	var lines: PackedStringArray = PackedStringArray()
	_line_kinds = PackedInt32Array()
	_line_indents = PackedInt32Array()
	_line_keys = PackedInt32Array()
	if not text.is_empty():
		var under: int = 0  # The indent of the bullet the lines above continue.
		for raw: String in text.replace("\r", "").split("\n"):
			var bullet: RegExMatch = _bullet.search(raw)
			var kind: int = _LINE_TEXT
			var indent: int = 0
			var line: String = raw
			if bullet == null and under > 0 and not raw.strip_edges().is_empty() \
					and (raw.begins_with(" ") or raw.begins_with("\t")):
				# An indented line under a bullet continues it, after its "• ".
				kind = _LINE_BULLET
				indent = under
				line = "  " + raw.strip_edges(true, false)
			elif bullet != null:
				kind = _LINE_BULLET
				var lead: String = bullet.get_string(1)
				indent = 1 + floori(lead.replace("\t", "  ").length() / 2.0)
				line = lead + "•" + raw.substr(lead.length() + 1)
			elif raw.strip_edges().is_empty():
				kind = _LINE_BLANK
				line = ""
			under = indent if kind == _LINE_BULLET else 0
			lines.append(line)
			_line_kinds.append(kind)
			_line_indents.append(indent)
			_line_keys.append(0)
	if not trailers.is_empty() and not lines.is_empty():
		lines.append("")
		_line_kinds.append(_LINE_BLANK)
		_line_indents.append(0)
		_line_keys.append(0)
	for trailer: Variant in trailers:
		var key: String = String((trailer as Dictionary).get("key", ""))
		lines.append(key + " " + String((trailer as Dictionary).get("value", "")))
		_line_kinds.append(_LINE_TRAILER)
		_line_indents.append(0)
		_line_keys.append(key.length())
	_shown_body = "\n".join(lines)


func _show_texts() -> void:
	var color: Color = get_theme_color(&"match_color", CommitList.LIST_THEME_TYPE)
	_hovered_link = {}
	_summary_links = _find_links(_summary_text)
	_body_links = _find_links(_shown_body)
	_summary.clear()
	_add_text(_summary, _summary_text, 0, _summary_text.length(), CommitHeader.spans(_summary_text, highlight),
			color, _summary_links)
	_draw_body(color)
	for chip: RefChip in ref_chips():
		chip.highlight = highlight


## The links in `text` (a commit's summary or message as shown).
func _find_links(text: String) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	if session == null or _shown_oid.is_empty() or text.is_empty():
		return out
	for link: Dictionary in session.message_links(text, _linked_commits):
		out.append(link)
	return out


## Adds `text[from, to)` to `label` with `marks` on `color` and the parts
## inside `links` as links (the link colour, underlined under the mouse).
func _add_text(label: RichTextLabel, text: String, from: int, to: int, marks: Array[Vector2i], color: Color,
		links: Array[Dictionary]) -> void:
	var at: int = from
	for link: Dictionary in links:
		var start: int = maxi(int(link["start"]), at)
		var end: int = mini(int(link["end"]), to)
		if end <= start:
			continue
		CommitHeader._add_marked(label, text, at, start, marks, color)
		label.push_meta(link, RichTextLabel.META_UNDERLINE_ON_HOVER, _link_tooltip(link))
		label.push_color(get_theme_color(&"link_color", THEME_TYPE))
		CommitHeader._add_marked(label, text, start, end, marks, color)
		label.pop()
		label.pop()
		at = end
	CommitHeader._add_marked(label, text, at, to, marks, color)


func _link_tooltip(link: Dictionary) -> String:
	if String(link.get("kind", "")) == "commit":
		return tr("Show commit %s") % ShortHash.of(String(link["target"]))
	return String(link["target"])


## Draws `_shown_body` line by line: blank lines half height, bullets
## indented, trailers muted (the key dimmer), `highlight` marked throughout.
func _draw_body(color: Color) -> void:
	_body.clear()
	var marks: Array[Vector2i] = CommitHeader.spans(_shown_body, highlight)
	var muted: Color = get_theme_color(&"trailer_color", THEME_TYPE)
	var key_color: Color = get_theme_color(&"trailer_key_color", THEME_TYPE)
	var size_now: int = _body.get_theme_font_size(&"normal_font_size")
	var at: int = 0
	var lines: PackedStringArray = _shown_body.split("\n")
	for i: int in lines.size():
		var line: String = lines[i]
		var kind: int = _line_kinds[i] if i < _line_kinds.size() else _LINE_TEXT
		if i > 0:
			_body.add_text("\n")
		match kind:
			_LINE_BLANK:
				_body.push_font_size(maxi(floori(size_now / 2.0), 1))
				_body.add_text("\u200b")
				_body.pop()
			_LINE_BULLET:
				_body.push_indent(_line_indents[i])
				_add_text(_body, _shown_body, at, at + line.length(), marks, color, _body_links)
				_body.pop()
			_LINE_TRAILER:
				var key: int = _line_keys[i]
				_body.push_font_size(maxi(size_now - 1, 1))
				_body.push_color(key_color)
				CommitHeader._add_marked(_body, _shown_body, at, at + key, marks, color)
				_body.pop()
				_body.push_color(muted)
				_add_text(_body, _shown_body, at + key, at + line.length(), marks, color, _body_links)
				_body.pop()
				_body.pop()
			_:
				_add_text(_body, _shown_body, at, at + line.length(), marks, color, _body_links)
		at += line.length() + 1


## Adds `text[from, to)` to `label` with the parts inside `spans` on
## `color`.
static func _add_marked(label: RichTextLabel, text: String, from: int, to: int, marks: Array[Vector2i],
		color: Color) -> void:
	var at: int = from
	for span: Vector2i in marks:
		var start: int = maxi(span.x, at)
		var end: int = mini(span.y, to)
		if end <= start:
			continue
		label.add_text(text.substr(at, start - at))
		label.push_bgcolor(color)
		label.add_text(text.substr(start, end - start))
		label.pop()
		at = end
	if to > at:
		label.add_text(text.substr(at, to - at))


## Where `query` is in `text` (any case), as [start, end) spans.
static func spans(text: String, query: String) -> Array[Vector2i]:
	var out: Array[Vector2i] = []
	if query.is_empty():
		return out
	var found: int = text.findn(query)
	while found >= 0:
		out.append(Vector2i(found, found + query.length()))
		found = text.findn(query, found + query.length())
	return out


func _apply_theme() -> void:
	_copy_hash.icon = AppTheme.icon(&"ActionCopy")
	var tint: Color = get_theme_color(&"icon_tint", THEME_TYPE)
	var icon_size: float = float(get_theme_constant(&"icon_size", THEME_TYPE))
	for entry: Array in [[%DateIcon, &"Clock"], [%HashIcon, &"GitCommit"]]:
		var rect: TextureRect = entry[0]
		rect.texture = AppTheme.icon(entry[1])
		rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		rect.custom_minimum_size = Vector2(icon_size, icon_size)
		rect.self_modulate = tint
	if is_node_ready():
		_show_texts()  # The match colour follows the theme.
		_update_cut.call_deferred()
