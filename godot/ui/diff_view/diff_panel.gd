class_name DiffPanel
extends VBoxContainer
## A file diff with its header (status icon, path, notes, +/− counts,
## whole file, unified or side by side) and the messages shown instead of lines
## (loading, binary, too large, no changes, errors). The path's folder is
## muted; a renamed file shows both paths, `src/util.rs → lib/util.rs`.
## Callers pass `RepoSession.diff_info()`-style dictionaries to `show_info`.
## A conflicted file (`content` `conflict`) shows its conflict blocks with a
## bar in the header (the sides' colours and names from `side_names`, the
## block at the cursor with previous / next, Show base), or a
## card with the choices of a conflict without blocks (`card_action`).
## The header's mode picker has a button per mode the diff offers
## (`diff_info`'s `viewer` and `modes`) and hides with fewer than two; a diff
## that does not offer its viewer's saved mode shows its first one without
## saving it. Every panel is in the `diff_panels` group so a mode chosen in one
## applies everywhere at once (`apply_saved_mode`).
## An image diff (`viewer` `image`, `diff_info`'s `image`) shows in an
## ImageDiffView with a Fit / 100% toggle and the sizes in the header; its
## bytes come from `set_image_source` and decode on worker threads, kept by
## side `id`. A binary image conflict's card previews ours and theirs.
## A Folded files group's header or a folder of a file list shows its files
## instead of a diff (`show_files_of`).
## A Markdown file (`viewer` `markdown`) also offers Preview: the document
## drawn with its changes marked (`MarkdownDiffView`, blocks from
## `set_markdown_source`).
## While the file typed in the diff has unsaved edits its path ends with a
## dot (`set_unsaved`); a file changed on disk under them gets a strip with
## Reload and Overwrite (`show_disk_changed`, `disk_action`).
## The header's options button (not on images) opens the diff's options:
## Show whitespace changes, greyed with the reason where hiding them does
## not apply, and Show minimap; its badge shows while whitespace changes
## are hidden. An image whose sides decode to the same pixels gets a Same
## pixels chip after its sizes.
## The Files view shows a whole file in one (`make_file`): the header has the
## path with its version's chip, Text and Preview for Markdown, a find button
## and only Show minimap in its options.

const GROUP: StringName = &"diff_panels"
## Nodes told `diff_mode_changed(viewer)` after a mode is chosen (a
## `DiffStream`, whose cards' heights follow the modes).
const MODE_LISTENERS: StringName = &"diff_mode_listeners"
## Icon, title and description of each mode, by `viewer:mode`.
const MODES: Dictionary[String, Array] = {
	"text:unified": [&"Panels1", "Unified", "Old and new lines in one column"],
	"text:split": [&"Panels2Alt", "Side by side", "Old lines on the left, new lines on the right"],
	"markdown:unified": [&"Panels1", "Unified", "Old and new lines in one column"],
	"markdown:split": [&"Panels2Alt", "Side by side", "Old lines on the left, new lines on the right"],
	"markdown:preview": [&"MarkdownPreview", "Preview", "The document as it reads, changes marked"],
	"image:split": [&"Panels2Alt", "Side by side", "Old image on the left, new image on the right"],
	"image:onion": [&"ImageOnion", "Onion skin", "New image over the old one, faded with the slider or Left/Right"],
	"image:swipe": [&"ImageSwipe", "Swipe", "Drag the divider: old image on its left, new on its right"],
	"image:difference": [&"ImageDifference", "Difference", "Changed pixels highlighted"],
}
## The modes of a file shown without changes (`make_file`), by mode.
const FILE_MODES: Dictionary[String, Array] = {
	"unified": [&"TextFile", "Text", "The file as it is written"],
	"preview": [&"MarkdownPreview", "Preview", "The document as it reads"],
}
## Decoded images kept, by side `id` (most recent last).
const IMAGE_CACHE: int = 6
## An SVG renders this much sharper than 100% (at most), for zooming in.
const SVG_SCALE: float = 4.0
const SVG_MAX_SIDE: float = 4096.0
## A larger image shows a preview this wide or tall until zoomed in past it.
const PREVIEW_SIDE: int = 2048
## Full-size images kept (in memory, not uploaded) behind their previews.
const FULL_IMAGES: int = 4
const BASE_TIP: String = "Show the base: the lines both sides started from"
## What an empty diff says, by status code, and its icon.
const EMPTY_TITLES: Dictionary[String, String] = {
	"A": "New empty file",
	"D": "Deleted an empty file",
	"R": "Renamed without changes",
	"C": "Copied without changes",
}
const EMPTY_ICONS: Dictionary[String, StringName] = {
	"A": &"FileAdded", "D": &"FileDeleted", "R": &"FileRenamed", "C": &"FileAdded",
}
## The diff options' ids (`options_popover`).
## What a click on a folder and on the file name of the path does.
const FOLDER_TIP: String = "Changed files in %s"
const FILE_TIP: String = "Open %s in Files"
const OPTION_WHITESPACE: String = "show_whitespace"
const OPTION_MINIMAP: String = "show_minimap"
## Why a diff cannot hide its whitespace changes (the greyed chip's tooltip).
const WHITESPACE_CHANGES: String = "Changes always shows every change"
const WHITESPACE_RESOLVER: String = "The resolver always shows every change"
const WHITESPACE_VERSIONS: String = "Versions always shows every change"
const WHITESPACE_MODIFIED: String = "Only on modified files"
const WHITESPACE_TEXT: String = "Only on text"

## The user asked to load a diff past the size limit.
signal load_full_requested()
## The user asked for more of gap `gap` (`up`, `down` or `all`).
signal expand_requested(gap: int, how: String)
## The user asked for the whole file (`true`) or only the changes.
signal whole_file_requested(whole: bool)
## The user toggled Show base of a conflicted file.
signal base_requested(show: bool)
## A conflict card's button: `ours`, `theirs`, `keep`, `delete` or `recreate`.
signal card_action(id: String)
## Show changes on a whitespace-only file's card: this file's diff with its
## whitespace changes, while Ignore whitespace stays on.
signal whitespace_shown_requested()
## The previous or next conflict block was asked for.
signal conflict_step_requested(forward: bool)
## A conflict without blocks asked to show the changed side's diff (`true`,
## Show changes on its card) or its card again (the bar's close button).
signal conflict_changes_requested(on: bool)
## Open was chosen on an image side (`old` or `new`) in its context menu.
signal open_side_requested(side: String)
## A Markdown preview's link to another file of the repository was clicked
## (repository-relative `path`; see `show_linked_file`).
signal file_link_requested(path: String)
## A button of the changed-on-disk strip: `reload` or `overwrite`.
signal disk_action(id: String)
## A card (`make_card`): its chevron, or a click on its header's empty
## part, asked to collapse or open it.
signal collapse_toggled()
## A card's header, or the path of any, was right-clicked at `at` (screen):
## the file's menu.
signal header_menu_requested(at: Vector2)
## With `path_links`: the file name or a folder (`src/app/`) of the header's
## path was clicked; `rect` is where `label` draws it.
signal path_clicked(path: String, label: Control, rect: Rect2)
## With `path_links`: a folder of the header's path was right-clicked at `at`
## (screen).
signal folder_menu_requested(folder: String, at: Vector2)
## A card's check box was clicked: include its whole file or leave it out.
signal card_pick_toggled(include: bool)
## A file panel's version chip was clicked (`make_file`).
signal version_requested()
## A card's sideways bar showed or hid, so the room under its last line
## changed (`card_bar_room`).
signal card_bar_toggled()

@onready var _status_icon: TextureRect = %StatusIcon
@onready var _path: RichTextLabel = %DiffPath
@onready var _stats: Label = %DiffStats
@onready var _added: Label = %DiffAdded
@onready var _removed: Label = %DiffRemoved
@onready var _counts: HBoxContainer = %Counts
## The units counted after the lines, in order.
const COUNT_UNITS: Array[StringName] = [&"words", &"chars"]
## After the line counts when words or characters show beside them.
var _lines_unit: Label = Label.new()
## The word and character groups, each after a divider: `{unit: {divider,
## added, removed, unit}}`, built in `_ready`.
var _count_groups: Dictionary[StringName, Dictionary] = {}
## The counts after the first group with whether each would show: they give
## way when the header has no room for them (`_fit_counts`).
var _count_extras: Dictionary[Control, bool] = {}
## Whether the header has room for the counts after the first group.
var _count_room: bool = true
## The path's narrowest width before the counts after the first give way.
const PATH_ROOM: float = 96.0
@onready var _layout_gap: Control = %LayoutGap
@onready var _view: DiffView = %DiffView
@onready var _message: Control = %DiffMessage
## Over the diff while it loads: blocking for a new file, over the old lines
## while the shown one loads again.
var _loading: LoadingIndicator = LoadingIndicator.new()
@onready var _message_label: Label = %DiffMessageLabel
@onready var _load_button: Button = %LoadButton
@onready var _retry: Button = %RetryButton
@onready var _switch: HBoxContainer = %LayoutSwitch
@onready var _whole_button: Button = %WholeFileButton
@onready var _header_panel: PanelContainer = $DiffHeaderPanel
@onready var _stack: Control = $DiffStack
## The files of the group or folder selected in the file list, made on first use.
var _files_page: FilesPage = null

## A card of `DiffStream` (`make_card`): a chevron leads the header, an
## outer scroll drives the lines, and there is no scroll column or minimap.
var is_card: bool = false
## A panel of the Files view (`make_file`): it shows whole files, not diffs.
var is_file: bool = false
## A file panel's path with its version's chip, and its find button.
var _versioned_path: VersionedPath = null
var _find_button: Button = null
var _chevron: Button = null
var _card_check: PickBox = null
var _collapsed: bool = false
## A card's diff controls (Whole file, the modes, options), hidden while it
## is collapsed.
var _card_tools: HBoxContainer = null
## Whether a card's header draws the line between files on its top edge
## (not at the stream's top edge, which has its own).
var _card_top_line: bool = true
## A card's header pushed up to its card's end: no line under it.
var _card_pushed: bool = false

## `kind:path` of the diff shown, to keep the scroll position on reloads.
var _shown: String = ""
## The empty state shown without a diff (`clear`): its title and icon.
var _placeholder: String = ""
var _placeholder_icon: StringName = &"TextFile"
## "No file selected", "No changes": shown instead of the message.
var _empty: EmptyState = EmptyState.create_compact()
## Status code of the diff shown ("A", "M", ...), or "".
var _code: String = ""
## The header's path is a link on its file name and each folder
## (`path_clicked`, `folder_menu_requested`): off where nobody listens.
var path_links: bool = false:
	set(value):
		path_links = value
		if is_node_ready():
			_show_path(_path_shown[0], _path_shown[1], _path_shown[2])
## Link -> where it starts and ends in the header's path, in pixels.
var _path_links: Dictionary[String, Vector2] = {}
## `[path, original_path, similarity]` of the header, redrawn on theme changes.
var _path_shown: Array = ["", "", -1]
## The path's tooltip while the mouse is on none of its links.
var _path_tip: String = ""
var _base_button: Button = Button.new()
## The diff's options: the header's button, its badge (whitespace changes
## hidden) and its popover (made in `_ready`).
var _options_button: Button = Button.new()
var _options_badge: CountBadge = CountBadge.new()
var _options: OptionsPopover = null
## Why the diff shown cannot hide its whitespace changes (a key), or "".
var _whitespace_reason: String = ""
## Same pixels, after an image's sizes.
var _same_pixels: Label = Label.new()
## A conflict without blocks: an icon over the message, the sides' sizes for a
## binary file, and buttons named after the sides.
var _card: HBoxContainer = HBoxContainer.new()
var _card_icon: TextureRect = TextureRect.new()
var _card_table: GridContainer = GridContainer.new()
## The resolver's part of the header: the sides' legend and the block at the
## cursor between previous and next.
var _conflict_bar: HBoxContainer = HBoxContainer.new()
var _legend: Array[Label] = []
var _block_position: Label = Label.new()
## The card of a conflict without blocks, shrunk to a bar over the changed
## side's diff (`conflict_bar` in the info): its text and its choices.
var _side_bar: PanelContainer = PanelContainer.new()
var _side_bar_icon: TextureRect = TextureRect.new()
var _side_bar_text: Label = Label.new()
var _side_bar_buttons: HBoxContainer = HBoxContainer.new()
## Over the diff of a file changed on disk under unsaved edits.
var _disk_bar: PanelContainer = PanelContainer.new()
var _disk_icon: TextureRect = TextureRect.new()
var _disk_text: Label = Label.new()
var _disk_buttons: Array[Button] = []
## The path ends with the unsaved dot.
var _unsaved: bool = false
## Why a file panel's text can't be typed in, a tooltip line (a lock follows
## the path), or "".
var _read_only: String = ""
## The path's tooltip line on a diff decoded from UTF-16 in Changes, which
## ticks only whole ("UTF-16 LE: tick the whole file in the list").
var _decoded_tip: String = ""
## The image viewer's context menu (Open) and the side it was opened on.
var _image_menu: ActionMenu = ActionMenu.new()
var _image_menu_side: String = ""
var _columns: Control = Control.new()
## Conflict blocks of the file shown (0 when it is no conflict).
var _blocks: int = 0
var _info: Dictionary = {}
## What draws the diff shown (`text`, `image`, `none`), the modes it offers in
## cycle order and the one shown.
var _viewer: String = "none"
var _modes: PackedStringArray = PackedStringArray()
var _mode: String = ""
## A mode shown in place of the saved one, where the diff offers it, until
## one is chosen; "" for the saved one. A Markdown file opened at a line
## shows its text.
var mode_once: String = ""
var _image_view: ImageDiffView = ImageDiffView.new()
## The binary conflict card's ours | theirs previews.
var _preview: ImageDiffView = ImageDiffView.new()
## A Markdown file's Preview mode.
var _markdown: MarkdownDiffView = MarkdownDiffView.new()
## `func(side: String) -> Dictionary`: `RepoSession.image_side` of the slot.
var _image_source: Callable = Callable()
## Worker tasks by token, and what each decodes: `[view, side, id]`.
var _tasks: Dictionary[int, int] = {}
var _pending: Dictionary[int, Array] = {}
var _next_token: int = 1
## `id -> [texture, size at 100%, whether the texture is a preview]`, and
## the ids from oldest to newest use.
var _cache: Dictionary[String, Array] = {}
var _cache_order: PackedStringArray = PackedStringArray()
## Decoded images waiting to upload, one a frame:
## `[view, side, id, image, full image or null, size at 100%]`.
var _uploads: Array[Array] = []
## Full images behind previews by id, and the ids from oldest to newest use.
var _full: Dictionary[String, Image] = {}
var _full_order: PackedStringArray = PackedStringArray()
## Size at 100% of each decoded image by id (an SVG's is only known decoded).
var _decoded_sizes: Dictionary[String, Vector2] = {}
## `pixel_hash` of each decoded image by id, from its full-resolution data.
var _pixel_hashes: Dictionary[String, String] = {}
## The image diff shown and its notes, for the header.
var _image_info: Dictionary = {}
var _image_notes: PackedStringArray = PackedStringArray()
## `kind:path` of the diffs whose only changes are endings that were asked
## to show as a diff (Show diff on their card), for this session.
static var _eol_full: Dictionary[String, bool] = {}
## `kind:path` of the diffs without changed lines (a rename, a mode change)
## whose file was asked for (Show file on their card), for this session.
static var _file_shown: Dictionary[String, bool] = {}


func _ready() -> void:
	add_to_group(GROUP)
	_message.add_sibling(_empty)
	_message.get_parent().add_child(_loading)
	_load_button.icon = AppTheme.icon(&"GitFetch")
	_load_button.pressed.connect(func() -> void: load_full_requested.emit())
	_retry.pressed.connect(func() -> void: Actions.run_action(&"diff.retry", _retry))
	_update_layout_tooltips()
	set_minimap_enabled(Core.diff_minimap())
	_view.expand_requested.connect(func(gap: int, how: String) -> void: expand_requested.emit(gap, how))
	_whole_button.icon = AppTheme.icon(&"ExpandAll")
	_whole_button.toggled.connect(func(on: bool) -> void:
		# Turning it off on a file without changed lines goes back to its card.
		if not on:
			_file_shown.erase(_shown)
		whole_file_requested.emit(on))
	_base_button.text = "Base"
	_base_button.icon = AppTheme.icon(&"GitCommit")
	_base_button.toggle_mode = true
	_base_button.focus_mode = Control.FOCUS_NONE
	_base_button.theme_type_variation = &"IconToggle"
	_base_button.tooltip_text = BASE_TIP
	_base_button.toggled.connect(func(on: bool) -> void: base_requested.emit(on))
	_base_button.hide()
	_whole_button.add_sibling(_base_button)
	_build_options()
	_build_count_groups()
	_build_conflict_bar()
	_same_pixels.theme_type_variation = &"SamePixelsChip"
	_same_pixels.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_same_pixels.mouse_filter = Control.MOUSE_FILTER_PASS
	_same_pixels.hide()
	_stats.add_sibling(_same_pixels)
	_card.alignment = BoxContainer.ALIGNMENT_CENTER
	_load_button.add_sibling(_card)
	_card.hide()
	_card_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_card_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_card_icon.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	_card_icon.hide()
	_message_label.add_sibling(_card_icon)
	_message_label.get_parent().move_child(_card_icon, _message_label.get_index())
	card_action.connect(_on_card_action)
	_card_table.columns = 3
	_card_table.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	_card_table.theme_type_variation = &"ConflictCardTable"
	_card_table.hide()
	_message_label.add_sibling(_card_table)
	# A long message (git's error with a path, say) wraps inside the pane.
	_message_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_message.resized.connect(_fit_message)
	_build_image_views()
	# The path's folders are cut to the header's width.
	_path.resized.connect(func() -> void:
		_show_path(_path_shown[0], _path_shown[1], _path_shown[2])
		_fit_counts())
	_path.meta_underlined = false
	_path.meta_clicked.connect(func(meta: Variant) -> void:
		path_clicked.emit(String(meta), _path, link_rect(String(meta))))
	_path.meta_hover_started.connect(func(meta: Variant) -> void:
		_path.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		_path.tooltip_text = tr(FOLDER_TIP if String(meta).ends_with("/") else FILE_TIP) % String(meta))
	_path.gui_input.connect(_on_path_input)
	_path.meta_hover_ended.connect(func(_meta: Variant) -> void:
		_path.mouse_default_cursor_shape = Control.CURSOR_ARROW
		# Only the tooltip: writing the path again here would drop the link
		# the mouse goes to next while the label reads it.
		_path.tooltip_text = _path_tip)
	_apply_theme()


## The options button at the header's right end, after the mode picker (as
## the file list's and File history's options buttons are), and its popover.
## The chips run the actions, so menus, the palette and every panel stay in
## step.
## Makes this panel a card of `DiffStream` (once, when ready).
func make_card() -> void:
	if is_card:
		return
	is_card = true
	_chevron = Button.new()
	_chevron.theme_type_variation = &"CardChevron"
	_chevron.focus_mode = Control.FOCUS_NONE
	_chevron.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_chevron.pressed.connect(func() -> void: collapse_toggled.emit())
	var row: HBoxContainer = _status_icon.get_parent() as HBoxContainer
	row.add_child(_chevron)
	row.move_child(_chevron, 0)
	# A Changes card's file check box, first (the column of the line boxes).
	_card_check = PickBox.new()
	_card_check.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_card_check.hide()
	_card_check.toggled_to.connect(func(include: bool) -> void: card_pick_toggled.emit(include))
	row.add_child(_card_check)
	row.move_child(_card_check, 0)
	row.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_card_tools = HBoxContainer.new()
	_card_tools.theme_type_variation = &"DiffHeaderRow"
	_card_tools.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	row.add_child(_card_tools)
	row.move_child(_card_tools, _whole_button.get_index())
	for control: Control in [_whole_button, _base_button, _switch, _options_button]:
		control.reparent(_card_tools, false)
	_header_panel.draw.connect(_draw_card_top_line)
	_header_panel.gui_input.connect(_on_card_header_input)
	_view.shows_scroll_bar = false
	_view.crosses_edges = true
	_view.get_parent().clip_contents = true
	_header_panel.theme_type_variation = &"CardHeader"
	# A card ends flush on its last line; only one wider than the view keeps
	# room under it for its sideways bar.
	_view.sideways_bar_toggled.connect(func(_bar_shown: bool) -> void:
		_view.bottom_padding = card_bar_room()
		card_bar_toggled.emit())
	show_collapsed(false)
	_apply_theme()


## Makes this panel show whole files (once, when ready).
func make_file() -> void:
	if is_file:
		return
	is_file = true
	_view.number_columns = 1
	var row: HBoxContainer = _path.get_parent() as HBoxContainer
	_versioned_path = VersionedPath.new()
	_versioned_path.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_versioned_path.path.path_links = true
	_versioned_path.path.folder_tip = "Show %s in the tree"
	_versioned_path.path.file_tip = "Show %s in the tree"
	_versioned_path.chip.pressed.connect(version_requested.emit)
	_path.add_sibling(_versioned_path)
	_path.hide()
	_layout_gap.hide()
	_find_button = Button.new()
	_find_button.icon = AppTheme.icon(&"Search")
	_find_button.focus_mode = Control.FOCUS_NONE
	_find_button.theme_type_variation = &"DetailsIconButton"
	_find_button.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_find_button.pressed.connect(func() -> void: Actions.run_action(&"diff.find", _find_button))
	_find_button.hide()
	row.add_child(_find_button)
	row.move_child(_find_button, _options_button.get_index())
	_options.set_heading(0, "File")
	_options.control(OPTION_WHITESPACE).hide()
	_update_layout_tooltips()


## A file panel's path and version chip.
func versioned_path() -> VersionedPath:
	return _versioned_path


func find_button() -> Button:
	return _find_button


## A file panel's card in place of a file it cannot show: `heading` under
## `icon`, with a button calling `pressed` when `button_label` is given. The
## header keeps the file's path and status.
func show_file_card(path: String, code: String, icon: StringName, heading: String, button_label: String = "",
		pressed: Callable = Callable(), button_icon: StringName = &"") -> void:
	clear()
	_show_code(code)
	_show_path(path, "", -1)
	_message.hide()
	_empty.show_compact(icon, heading, button_label, pressed, button_icon)
	_empty.show()


## Shows or hides the line between files on the card header's top edge.
func set_card_top_line(shown: bool) -> void:
	if shown != _card_top_line:
		_card_top_line = shown
		_header_panel.queue_redraw()


func card_top_line() -> bool:
	return _card_top_line


## Whether the header sits at its card's end (pushed up by the next card's
## header, or a collapsed card): it then draws no line under it.
func set_card_pushed(pushed: bool) -> void:
	if pushed != _card_pushed:
		_card_pushed = pushed
		_show_card_header_style()


func card_bottom_line() -> bool:
	return _header_panel.theme_type_variation == &"CardHeader"


func _show_card_header_style() -> void:
	_header_panel.theme_type_variation = &"CardHeaderCollapsed" if _collapsed or _card_pushed else &"CardHeader"


## The diff controls of a card's header (hidden while it is collapsed).
func card_tools() -> Control:
	return _card_tools


func _draw_card_top_line() -> void:
	if _card_top_line:
		_header_panel.draw_rect(Rect2(0.0, 0.0, _header_panel.size.x, 1.0),
				get_theme_color(&"separator_color", DiffStream.THEME_TYPE))


## Room a card keeps under its last line: its sideways bar's height while
## the bar shows, else none.
## The height of the bar over a conflict's changed side (`conflict_bar`).
func side_bar_height() -> float:
	return _side_bar.get_combined_minimum_size().y


## The room a binary image conflict's previews take above its card's text.
func card_preview_room() -> float:
	var box: BoxContainer = _card.get_parent() as BoxContainer
	return _preview.get_combined_minimum_size().y + (float(box.get_theme_constant(&"separation")) if box != null else 0.0)


## The height of the card's icon, text, sizes, previews and buttons as shown.
func card_content_height() -> float:
	return (_card.get_parent() as Control).get_combined_minimum_size().y


## Whether `info`'s card previews the sides of a binary image conflict.
static func previews_conflict(info: Dictionary) -> bool:
	var image: Dictionary = info.get("image", {})
	return String(info.get("content", "")) == "conflict" \
			and String((info.get("conflict", {}) as Dictionary).get("kind", "")) == "binary" \
			and not image.is_empty() and not _too_large(image)


func card_bar_room() -> float:
	return _view.sideways_bar_height() if _view.scroll_axes().x == 1 else 0.0


## The card's chevron: pointing right while it is collapsed; collapsed, its
## header shows the file without the diff controls.
func show_collapsed(collapsed: bool) -> void:
	_collapsed = collapsed
	if _chevron == null:
		return
	_card_tools.visible = not collapsed
	_show_card_header_style()
	_chevron.icon = AppTheme.icon(&"GuiTreeArrowRight" if collapsed else &"GuiTreeArrowDown")
	_chevron.tooltip_text = tr("Expand") if collapsed else tr("Collapse")


## A card's body shows `inner` pixels down a body `full` pixels tall: the
## image viewer, the Markdown preview and the messages are laid out whole
## and moved up by `inner` (the lines' view is driven instead, see
## `VirtualList.drive_scroll_offset`).
func set_card_slice(inner: float, full: float) -> void:
	for child: Node in _view.get_parent().get_children():
		var control: Control = child as Control
		if control == null or control == _view:
			continue
		control.anchor_top = 0.0
		control.anchor_bottom = 0.0
		control.offset_top = -inner
		control.offset_bottom = full - inner


## Shows the card's file check box in `state` (`all`, `partial`, `none`),
## dimmed when `locked`; "" hides it (a file whose lines take no ticks).
func show_card_pick(state: String, locked: bool = false, tooltip: String = "") -> void:
	if _card_check == null:
		return
	_card_check.visible = not state.is_empty()
	if state.is_empty():
		return
	_card_check.state = state
	_card_check.dim = locked
	_card_check.tooltip_text = tooltip


## The card's file check box, or null on a panel that is not a card.
func card_check() -> PickBox:
	return _card_check


## The card's chevron (for tests).
func chevron() -> Button:
	return _chevron


## The header's height (a card's height while it is collapsed).
func header_height() -> float:
	return _header_panel.get_combined_minimum_size().y


## The header (a card's header shows its file, pinned while the card scrolls).
func header_panel() -> PanelContainer:
	return _header_panel


func _on_card_header_input(event: InputEvent) -> void:
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse == null or not mouse.pressed:
		return
	if mouse.button_index == MOUSE_BUTTON_RIGHT:
		header_menu_requested.emit(_header_panel.get_screen_position() + mouse.position)
		_header_panel.accept_event()
	elif mouse.button_index == MOUSE_BUTTON_LEFT and not mouse.double_click:
		collapse_toggled.emit()
		_header_panel.accept_event()


## A right click on the path: a folder's menu on a folder, else the file's.
func _on_path_input(event: InputEvent) -> void:
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse == null or not mouse.pressed or mouse.button_index != MOUSE_BUTTON_RIGHT \
			or String(_path_shown[0]).is_empty() or bool(_info.get("message", false)):
		return
	var at: Vector2 = _path.get_screen_position() + mouse.position
	var link: String = link_at(mouse.position.x)
	_path.accept_event()
	if link.ends_with("/"):
		folder_menu_requested.emit(link, at)
	else:
		header_menu_requested.emit(at)


## The link drawn at `x` of the header's path: a folder (`src/app/`), the
## path over the file name, or "". The label finds one by the mouse alone.
func link_at(x: float) -> String:
	for link: String in _path_links:
		var span: Vector2 = _path_links[link]
		if x >= span.x and x < span.y:
			return link
	return ""


## Where `link` (`link_at`) is drawn in the header's path (empty: nowhere).
func link_rect(link: String) -> Rect2:
	var span: Vector2 = _path_links.get(link, Vector2.ZERO)
	return Rect2(span.x, 0.0, span.y - span.x, _path.size.y)


## The header's path (its tooltip and hit tests are the label's).
func path_control() -> RichTextLabel:
	return _path


## The mode a diff described by `info` shows: the saved mode of its viewer
## when offered, else its first one ("" for none).
static func shown_mode(info: Dictionary) -> String:
	var viewer_id: String = String(info.get("viewer", "none"))
	var offered: PackedStringArray = info.get("modes", PackedStringArray())
	var saved: String = Core.diff_mode(viewer_id) if viewer_id != "none" else ""
	return saved if saved in offered else (offered[0] if not offered.is_empty() else "")


## What a card's body shows for `info` (`show_info`'s choice): `lines`,
## `image`, `preview` (a Markdown file in Preview) or `message` (a card,
## a message or the loading state). A resolver with blocks (or typed in)
## shows lines.
static func body_kind(info: Dictionary) -> String:
	var state: String = String(info.get("state", "none"))
	if state != "ready":
		return "message"
	var viewer_id: String = String(info.get("viewer", "none"))
	var content: String = String(info.get("content", "text"))
	var key: String = String(info.get("kind", "")) + ":" + String(info.get("path", ""))
	if viewer_id == "image" and info.has("image") and content != "conflict":
		return "message" if _too_large(info.get("image", {})) else "image"
	if bool(info.get("whitespace_only", false)):
		return "message"
	if content in ["text", "combined", "empty"] and bool(info.get("eol_only", false)) and not _eol_full.has(key):
		return "message"
	match content:
		"conflict":
			var conflict: Dictionary = info.get("conflict", {})
			var text: bool = String(conflict.get("kind", "")) in ["content", "add_add"] \
					and (int(conflict.get("blocks", 0)) > 0 or bool(info.get("edited", false)))
			return "lines" if text else "message"
		"text", "combined":
			var preview: bool = viewer_id == "markdown" and shown_mode(info) == "preview" and content == "text"
			return "preview" if preview else "lines"
		"empty":
			return "lines" if bool(info.get("whole", false)) and int(info.get("line_count", 0)) > 0 else "message"
	return "message"


func _build_options() -> void:
	_options = OptionsPopover.new()
	_options.add_section("Diff", &"", &"TextFile")
	var chips: Array[Dictionary] = [
		{"id": OPTION_WHITESPACE, "icon": "Whitespace", "label": "Show whitespace changes",
			"action": "diff.ignore_whitespace", "value": not Core.diff_ignore_whitespace(), "default": true},
		{"id": OPTION_MINIMAP, "icon": "Minimap", "label": "Show minimap", "action": "diff.toggle_minimap",
			"value": Core.diff_minimap(), "default": true, "counted": false},
	]
	_options.add_chips("", chips)
	_options.changed.connect(func(id: String, value: Variant) -> void:
		if id == OPTION_WHITESPACE and bool(value) == Core.diff_ignore_whitespace():
			Actions.run_action(&"diff.ignore_whitespace", _options_button)
		elif id == OPTION_MINIMAP and bool(value) != Core.diff_minimap():
			Actions.run_action(&"diff.toggle_minimap", _options_button)
		update_options())
	add_child(_options)
	_options_button.icon = AppTheme.icon(&"Sliders")
	_options_button.focus_mode = Control.FOCUS_NONE
	_options_button.theme_type_variation = &"DetailsIconButton"
	_options_button.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_options_button.tooltip_text = tr("Diff options")
	_options_button.pressed.connect(func() -> void:
		update_options()
		_options.open_below(_options_button))
	_options_button.add_child(_options_badge)
	_options_button.hide()
	_switch.add_sibling(_options_button)


## Shows the saved diff options in the popover: whitespace changes as the
## setting has them where hiding applies, else shown and greyed with the
## reason; the badge counts them hidden.
func update_options() -> void:
	if _options == null:
		return
	var applies: bool = _whitespace_reason.is_empty()
	_options.set_value(OPTION_WHITESPACE, not Core.diff_ignore_whitespace() if applies else true)
	_options.set_disabled(OPTION_WHITESPACE, _whitespace_reason)
	_options.set_value(OPTION_MINIMAP, Core.diff_minimap())
	_options_badge.count = _options.count()


func _build_image_views() -> void:
	_image_view.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_image_view.hide()
	_view.add_sibling(_image_view)
	_image_view.view_changed.connect(func() -> void: _sharpen(_image_view))
	_image_view.side_menu_requested.connect(_show_image_menu)
	add_child(_image_menu)
	set_process(false)
	_preview.interactive = false
	_preview.mode = "split"
	_preview.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	_preview.hide()
	_card.add_sibling(_preview)
	_card.get_parent().move_child(_preview, _card.get_index())
	_markdown.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_markdown.hide()
	_view.add_sibling(_markdown)
	_markdown.attach_strip()
	_markdown.file_link_clicked.connect(func(path: String, anchor: String) -> void:
		if path == String(_info.get("path", "")):
			_markdown.scroll_to_anchor(anchor)
		else:
			file_link_requested.emit(path))


func _exit_tree() -> void:
	# Every task must be waited for; results still queued find no task.
	for token: int in _tasks:
		WorkerThreadPool.wait_for_task_completion(_tasks[token])
	_tasks.clear()
	_pending.clear()


func _build_conflict_bar() -> void:
	_conflict_bar.theme_type_variation = &"DiffHeaderRow"
	for i: int in 2:
		var legend: Label = Label.new()
		legend.theme_type_variation = &"DimLabel"
		_legend.append(legend)
		var swatch: TextureRect = TextureRect.new()
		swatch.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
		swatch.name = "Swatch"
		var pair: HBoxContainer = HBoxContainer.new()
		pair.theme_type_variation = &"StatRow"
		pair.add_child(swatch)
		pair.add_child(legend)
		_conflict_bar.add_child(pair)
	var gap: Control = Control.new()
	gap.custom_minimum_size.x = 8.0
	_conflict_bar.add_child(gap)
	for entry: Array in [[&"conflict.previous", false], [&"conflict.next", true]]:
		var button: Button = Button.new()
		button.theme_type_variation = &"IconToggle"
		button.focus_mode = Control.FOCUS_NONE
		button.icon = Actions.icon(entry[0])
		button.tooltip_text = Actions.tooltip(entry[0], false)
		var forward: bool = entry[1]
		button.pressed.connect(func() -> void: conflict_step_requested.emit(forward))
		if forward:
			_block_position.theme_type_variation = &"DimLabel"
			_block_position.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
			_conflict_bar.add_child(_block_position)
		_conflict_bar.add_child(button)
	_conflict_bar.hide()
	_stats.add_sibling(_conflict_bar)
	resized.connect(_fit_conflict_bar)
	_view.selection_changed.connect(_update_block_position)
	# Side by side, each column's side above it, pinned while the lines scroll.
	var stack: Control = _view.get_parent()
	stack.add_sibling(_columns)
	move_child(_columns, stack.get_index())
	_columns.draw.connect(_draw_columns)
	_view.resized.connect(_columns.queue_redraw)
	_columns.hide()
	_build_side_bar(stack)
	_build_disk_bar(stack)


func _build_disk_bar(stack: Control) -> void:
	_disk_bar.theme_type_variation = &"DiskChangedBar"
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"DiffHeaderRow"
	_disk_bar.add_child(row)
	_disk_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_disk_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_disk_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	row.add_child(_disk_icon)
	_disk_text.text = "Changed on disk since you started editing"
	_disk_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_disk_text.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_disk_text.clip_text = true
	_disk_text.mouse_filter = Control.MOUSE_FILTER_PASS
	_disk_text.tooltip_text = "Reload drops your edits (Ctrl+Z brings them back); Overwrite saves them over the file"
	row.add_child(_disk_text)
	for entry: Array in [["reload", "Reload", &"Reload"], ["overwrite", "Overwrite", &"Save"]]:
		var button: Button = Button.new()
		button.text = String(entry[1])
		button.focus_mode = Control.FOCUS_NONE
		button.set_meta(&"icon", entry[2])
		var id: String = String(entry[0])
		button.pressed.connect(func() -> void: disk_action.emit(id))
		row.add_child(button)
		_disk_buttons.append(button)
	stack.add_sibling(_disk_bar)
	move_child(_disk_bar, stack.get_index())
	_disk_bar.hide()


## Shows the strip of a file changed on disk under unsaved edits.
func show_disk_changed(on: bool) -> void:
	_disk_bar.visible = on


## The height the changed-on-disk strip adds under a card's header (it
## stays there, pinned with the header, while the card scrolls).
func card_disk_room() -> float:
	var shown: bool = _disk_bar.visible
	_disk_bar.show()
	var room: float = _disk_bar.get_combined_minimum_size().y + float(get_theme_constant(&"separation"))
	_disk_bar.visible = shown
	return room


## The changed-on-disk strip (for tests): `text · button · button`, or ""
## when it is hidden.
func disk_bar_text() -> String:
	if not _disk_bar.visible:
		return ""
	var parts: PackedStringArray = PackedStringArray([tr(_disk_text.text)])
	for button: Button in _disk_buttons:
		parts.append(tr(button.text))
	return " · ".join(parts)


## Ends the path with the unsaved dot.
func set_unsaved(on: bool) -> void:
	if on == _unsaved:
		return
	_unsaved = on
	_show_path(_path_shown[0], _path_shown[1], _path_shown[2])


func is_unsaved_shown() -> bool:
	return _unsaved


## Ends a file panel's path with a lock whose tooltip is `reason` ("" for
## none).
func set_read_only(reason: String) -> void:
	if reason != _read_only:
		_read_only = reason
		_show_path(_path_shown[0], _path_shown[1], _path_shown[2])


func read_only_reason() -> String:
	return _read_only


## A file panel's path is followed by the unsaved dot, or by a lock on a file
## that can't be typed in.
func _mark_file_path(path: String) -> void:
	var label: PathLabel = _versioned_path.path
	var font_size: int = get_theme_font_size(&"font_size", &"Label")
	if path.is_empty() or (not _unsaved and _read_only.is_empty()):
		_versioned_path.show_mark(null, Vector2.ZERO)
	elif _unsaved:
		var dot: float = FileRowPainter.unsaved_dot_size(font_size)
		_versioned_path.show_mark(AppTheme.dot(get_theme_color(&"unsaved_color", FileRowPainter.THEME_TYPE)),
				Vector2(dot * 1.5, dot * 2.0))
		label.tooltip_text += "\n" + tr("Unsaved edits")
	else:
		_versioned_path.show_mark(AppTheme.icon(&"Lock"), Vector2.ONE * float(font_size))
		label.tooltip_text += "\n" + _read_only


func _build_side_bar(stack: Control) -> void:
	_side_bar.theme_type_variation = &"ConflictSideBar"
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"DiffHeaderRow"
	_side_bar.add_child(row)
	_side_bar_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_side_bar_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_side_bar_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	row.add_child(_side_bar_icon)
	_side_bar_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_side_bar_text.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_side_bar_text.clip_text = true
	_side_bar_text.mouse_filter = Control.MOUSE_FILTER_PASS
	row.add_child(_side_bar_text)
	_side_bar_buttons.theme_type_variation = &"DiffHeaderRow"
	row.add_child(_side_bar_buttons)
	var close: Button = Button.new()
	close.theme_type_variation = &"IconToggle"
	close.focus_mode = Control.FOCUS_NONE
	close.icon = AppTheme.icon(&"Close")
	close.tooltip_text = "Hide changes"
	close.pressed.connect(hide_conflict_changes)
	row.add_child(close)
	stack.add_sibling(_side_bar)
	move_child(_side_bar, stack.get_index())
	_side_bar.hide()


## Hide changes (the side bar's ×): back to the conflict's card, which
## stops remembering that its changes were shown.
func hide_conflict_changes() -> void:
	_file_shown.erase("conflict:" + String(_info.get("path", "")))
	conflict_changes_requested.emit(false)


## Shows the bar of the conflict without blocks `bar` (`{kind, side}`, from
## `conflict_bar`) over its changed side's diff; hidden for an empty `bar`.
func _show_side_bar(bar: Dictionary, names: PackedStringArray) -> void:
	_side_bar.visible = not bar.is_empty()
	if bar.is_empty():
		return
	var choice: Array = _conflict_choice(String(bar.get("kind", "")), String(bar.get("side", "")), names)
	_side_bar_text.text = String(choice[0])
	_side_bar_text.tooltip_text = _side_bar_text.text
	var side: float = float(get_theme_font_size(&"font_size", &"Label")) + 2.0
	_side_bar_icon.custom_minimum_size = Vector2(side, side)
	_side_bar_icon.texture = FileRowPainter.code_icon(String(choice[2]))
	_side_bar_icon.self_modulate = FileRowPainter.code_color(self, String(choice[2]))
	for child: Node in _side_bar_buttons.get_children():
		_side_bar_buttons.remove_child(child)
		child.queue_free()
	for button_info: Array in choice[1]:
		var button: Button = Button.new()
		button.text = String(button_info[1])
		button.icon = button_info[2] as Texture2D
		button.focus_mode = Control.FOCUS_NONE
		var id: String = String(button_info[0])
		button.pressed.connect(func() -> void: card_action.emit(id))
		_side_bar_buttons.add_child(button)


## The bar over a conflict's side diff (for tests): `text · button ·
## button`, or "" when it is hidden.
func side_bar_text() -> String:
	if not _side_bar.visible:
		return ""
	var parts: PackedStringArray = PackedStringArray([_side_bar_text.text])
	for child: Node in _side_bar_buttons.get_children():
		parts.append((child as Button).text)
	return " · ".join(parts)


## Shows the column names while side by side shows conflict blocks.
func _update_columns() -> void:
	_columns.visible = _blocks > 0 and _view.side_by_side
	_columns.queue_redraw()


## "● main  ours" over the left column, "● topic  theirs" over the right one,
## lined up with the text.
func _draw_columns() -> void:
	var font: Font = get_theme_font(&"font", &"Label")
	var font_size: int = get_theme_font_size(&"header_font_size", DiffView.DIFF_THEME_TYPE)
	var height: float = _columns.size.y
	_columns.draw_rect(Rect2(Vector2.ZERO, _columns.size), get_theme_color(&"gutter_bg", DiffView.DIFF_THEME_TYPE))
	var baseline: float = (height + font.get_ascent(font_size) - font.get_descent(font_size)) / 2.0
	for i: int in 2:
		var x: float = _view.text_left(i)
		var dot: float = roundf(height * 0.4)
		_columns.draw_circle(Vector2(x - dot, height / 2.0), dot / 2.0,
				get_theme_color(&"ours_mark" if i == 0 else &"theirs_mark", DiffView.DIFF_THEME_TYPE), true, -1.0, true)
		var name_text: String = _legend[i].text
		_columns.draw_string(font, Vector2(x + 4.0, baseline), name_text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size,
				get_theme_color(&"text_color", DiffView.DIFF_THEME_TYPE))
		x += 4.0 + font.get_string_size(name_text + "  ", HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
		_columns.draw_string(font, Vector2(x, baseline), ["ours", "theirs"][i], HORIZONTAL_ALIGNMENT_LEFT, -1, font_size,
				get_theme_color(&"line_number_color", DiffView.DIFF_THEME_TYPE))


## "1 of 3" for the block at the diff's cursor, else "3 conflicts".
func _update_block_position() -> void:
	var block: int = _view.row_block(_view.cursor) if _view.cursor >= 0 else -1
	if block >= 0:
		_block_position.text = tr("%d of %d") % [block + 1, _blocks]
	else:
		_block_position.text = tr("1 conflict") if _blocks == 1 else tr("%d conflicts") % _blocks


## The resolver's header part for `blocks` conflict blocks between sides
## `names` (ours, theirs); hidden for 0.
## `tips` (when given, ours then theirs) replace a side's name in its legend's
## tooltip.
func _show_conflict_bar(blocks: int, names: PackedStringArray, tips: PackedStringArray = PackedStringArray()) -> void:
	_blocks = blocks
	_view.block_count = blocks
	_conflict_bar.visible = blocks > 0
	_update_columns()
	if blocks == 0:
		return
	for i: int in 2:
		_legend[i].text = names[i] if names.size() == 2 else ["ours", "theirs"][i]
		var tip: String = tips[i] if tips.size() == 2 and not tips[i].is_empty() else _legend[i].text
		_legend[i].tooltip_text = "%s (%s)" % [tip, ["ours", "theirs"][i]]
		_legend[i].mouse_filter = Control.MOUSE_FILTER_PASS
		var swatch: TextureRect = _legend[i].get_parent().get_node("Swatch")
		swatch.texture = AppTheme.swatch(get_theme_color(&"ours_mark" if i == 0 else &"theirs_mark", DiffView.DIFF_THEME_TYPE))
	_update_block_position()
	_fit_conflict_bar()


## Hides the sides' legend when the header can't hold the resolver's bar
## and still show some of the path (a narrow card): the blocks' lines and
## Use buttons name the sides too.
func _fit_conflict_bar() -> void:
	if _legend.size() != 2 or not _conflict_bar.visible:
		return
	var separation: float = float(_conflict_bar.get_theme_constant(&"separation"))
	var legend: float = 0.0
	for label: Label in _legend:
		legend += (label.get_parent() as Control).get_combined_minimum_size().x + separation
	var shown: bool = conflict_legend_shown()
	var need: float = _header_panel.get_combined_minimum_size().x + (0.0 if shown else legend)
	var path_room: float = float(get_theme_default_font_size()) * 8.0
	var fits: bool = need + path_room <= size.x
	if fits != shown:
		for label: Label in _legend:
			(label.get_parent() as Control).visible = fits


## Whether the bar shows the sides' legend (for tests).
func conflict_legend_shown() -> bool:
	return _legend.size() == 2 and (_legend[0].get_parent() as Control).visible


## The legend's tooltips, ours then theirs (for tests).
func conflict_legend_tips() -> PackedStringArray:
	return PackedStringArray([_legend[0].tooltip_text, _legend[1].tooltip_text]) if _legend.size() == 2 \
			else PackedStringArray()


## The legend's names, "1 of 3" and whether the bar shows (for tests).
func conflict_bar_text() -> String:
	if not _conflict_bar.visible:
		return ""
	return "%s · %s · %s" % [_legend[0].text, _legend[1].text, _block_position.text]


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and _loading.get_parent() == null:
		_loading.free()  # Never added: freed without ever being ready.
		_empty.free()
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		_update_layout_tooltips()
		_update_same_pixels()
		if not _info.is_empty():
			show_info(_info)
		else:
			_show_placeholder()
		_show_code(_code)
		_show_path(_path_shown[0], _path_shown[1], _path_shown[2])
		show_collapsed(_collapsed)


func _update_layout_tooltips() -> void:
	_retry.text = tr("Retry")
	_options_button.tooltip_text = tr("Options") if is_file else tr("Diff options")
	if _find_button != null:
		_find_button.tooltip_text = Actions.tooltip(&"diff.find")
	var shortcut: String = Actions.shortcut_text(&"diff.cycle_mode")
	var cycle: ActionRegistry.Action = Actions.get_action(&"diff.cycle_mode")
	for child: Node in _switch.get_children():
		var button: Button = child as Button
		var entry: Array = _mode_entry(String(button.get_meta(&"mode")))
		if entry.is_empty():
			continue
		var tip: String = TooltipCard.text_for(tr(String(entry[1])), "", PackedStringArray([tr(String(entry[2]))]))
		if not shortcut.is_empty() and cycle != null:
			tip += "\n%s%s%s" % [cycle.menu_label, TooltipCard.SHORTCUT_SEPARATOR, shortcut]
		button.tooltip_text = tip



## Icon, title and description of `mode_id` in this panel's viewer, or [].
func _mode_entry(mode_id: String) -> Array:
	return FILE_MODES.get(mode_id, []) if is_file else MODES.get("%s:%s" % [_viewer, mode_id], [])


## The diff info shown (`RepoSession.diff_info`'s shape), or empty.
func diff_info() -> Dictionary:
	return _info


## The panel `diff` is the view of, or null.
static func of(diff: DiffView) -> DiffPanel:
	var node: Node = diff
	while node != null and not node is DiffPanel:
		node = node.get_parent()
	return node as DiffPanel

func view() -> DiffView:
	return _view


## The picker's button of `mode` (such as `split`), or null when it shows none.
func mode_button(mode_id: String) -> Button:
	if not _switch.visible:
		return null
	for child: Node in _switch.get_children():
		if String(child.get_meta(&"mode")) == mode_id:
			return child as Button
	return null


## Whether the picker shows (the diff offers two modes or more).
func picker_visible() -> bool:
	return _switch.visible


## The modes the diff shown offers, in cycle order.
func modes() -> PackedStringArray:
	return _modes


## The mode shown, such as `unified`; "" when the diff offers none.
func mode() -> String:
	return _mode


## What draws the diff shown: `text`, `markdown`, `image` or `none`.
func viewer() -> String:
	return _viewer


## Whether the diff on screen offers more than one mode.
func can_cycle_mode() -> bool:
	return is_visible_in_tree() and _modes.size() >= 2


## Shows the next offered mode, wrapping, and saves it for this viewer.
func cycle_mode() -> void:
	if _modes.size() < 2:
		return
	choose_mode(_modes[(_modes.find(_mode) + 1) % _modes.size()])


## Shows `mode_id` and saves it for this viewer; every panel showing the same
## viewer follows.
func choose_mode(mode_id: String) -> void:
	if not mode_id in _modes:
		return
	Core.set_diff_mode(_viewer, mode_id)
	get_tree().call_group(GROUP, &"apply_saved_mode", _viewer)
	get_tree().call_group(MODE_LISTENERS, &"diff_mode_changed", _viewer)


## Shows `viewer_id`'s saved mode again (after it changed) if it is the viewer shown.
func apply_saved_mode(viewer_id: String) -> void:
	if viewer_id == _viewer:
		mode_once = ""
		var previewed: bool = _markdown.visible
		_set_offered(_viewer, _modes)
		# Preview and the lines are drawn by different views.
		if previewed != showing_preview() and not _info.is_empty():
			show_info(_info)


## Whether a Markdown file shows in Preview.
func showing_preview() -> bool:
	return _viewer == "markdown" and _mode == "preview"


## The Markdown preview (it shows only in the Preview mode).
func markdown_view() -> MarkdownDiffView:
	return _markdown


## Whether the Markdown preview is on screen with changes to move between.
func can_jump_in_preview() -> bool:
	return is_visible_in_tree() and _markdown.visible and not _markdown.changes().is_empty()


## Where a Markdown preview's rows come from: `func(start: int, count:
## int) -> Array` (`RepoSession.markdown_blocks` of the panel's slot), its
## pictures: `func(index: int) -> Dictionary` (`RepoSession.
## markdown_image`), and what opens its gaps: `func(gap: int, how: String)`
## (`RepoSession.expand_markdown`).
func set_markdown_source(source: Callable, image_source: Callable, expander: Callable = Callable()) -> void:
	_markdown.source = source
	_markdown.image_source = image_source
	_markdown.expander = expander


## A preview's link to `path` (repository-relative) in `toplevel`: selects
## it in `list` (a file list with `path_at`) when listed, else opens the
## working copy in its default app. Returns false when neither is there.
static func show_linked_file(list: VirtualList, toplevel: String, path: String) -> bool:
	if list != null:
		for row: int in list.row_count():
			if String(list.call(&"path_at", row)) == path:
				list.select_only(row)
				list.scroll_to_row(row)
				return true
	var full: String = toplevel.path_join(path)
	if full.begins_with("ssh://"):
		return OpenWith.open_path(full) == OK
	if toplevel.is_empty() or not (FileAccess.file_exists(full) or DirAccess.dir_exists_absolute(full)):
		return false
	return RepoOps.opener.call(full) == OK


## Shows the modes `offered` of `viewer_id` in the picker (hidden for fewer
## than two) and switches to the saved mode, else the first one offered.
func _set_offered(viewer_id: String, offered: PackedStringArray) -> void:
	var rebuild: bool = viewer_id != _viewer or offered != _modes
	_viewer = viewer_id
	_modes = offered
	var saved: String = Core.diff_mode(viewer_id) if viewer_id != "none" else ""
	_mode = saved if saved in offered else (offered[0] if not offered.is_empty() else "")
	if mode_once in offered:
		_mode = mode_once
	if rebuild:
		_build_switch()
	for child: Node in _switch.get_children():
		(child as Button).set_pressed_no_signal(String(child.get_meta(&"mode")) == _mode)
	if _viewer == "text" or _viewer == "markdown":
		_view.side_by_side = _mode == "split"
	elif _viewer == "image":
		_image_view.mode = _mode
	_update_columns()


func _build_switch() -> void:
	for child: Node in _switch.get_children():
		_switch.remove_child(child)
		child.queue_free()
	_switch.visible = _modes.size() >= 2
	if not _switch.visible:
		return
	var group: ButtonGroup = ButtonGroup.new()
	for i: int in _modes.size():
		var id: String = _modes[i]
		var button: Button = Button.new()
		button.toggle_mode = true
		button.focus_mode = Control.FOCUS_NONE
		button.button_group = group
		if i == 0:
			button.theme_type_variation = &"IconSegmentFirst"
		elif i == _modes.size() - 1:
			button.theme_type_variation = &"IconSegmentLast"
		else:
			button.theme_type_variation = &"IconSegmentMiddle"
		button.set_meta(&"mode", id)
		var entry: Array = _mode_entry(id)
		if not entry.is_empty():
			button.icon = AppTheme.icon(entry[0])
		button.pressed.connect(func() -> void:
			if id != _mode:
				choose_mode(id))
		_switch.add_child(button)
	_update_layout_tooltips()


## The Show whole file button.
func whole_file_button() -> Button:
	return _whole_button


## Whether the diff shown can switch between its changes and the whole file.
func can_toggle_whole_file() -> bool:
	return is_visible_in_tree() and _whole_button.visible


func can_retry() -> bool:
	return is_visible_in_tree() and _retry.visible


## Shows the whole file, or only the changes again.
func toggle_whole_file() -> void:
	if can_toggle_whole_file():
		_whole_button.button_pressed = not _whole_button.button_pressed


## Where an image diff's sides come from: `func(side: String) -> Dictionary`
## (`RepoSession.image_side` of the panel's slot, `old` or `new`).
func set_image_source(source: Callable) -> void:
	_image_source = source


## The image viewer (for tests).
func image_view() -> ImageDiffView:
	return _image_view


## The binary conflict card's previews (for tests).
func image_preview() -> ImageDiffView:
	return _preview


## Whether images are still decoding.
func images_pending() -> bool:
	return not _pending.is_empty() or not _uploads.is_empty()


## Where lines come from: `func(start, count) -> Array` (see DiffView).
func set_source(source: Callable) -> void:
	_view.source = source


## Where side-by-side rows come from (see DiffView).
func set_split_source(source: Callable) -> void:
	_view.split_source = source


## Where the minimap's tiles, overview and strip positions come from (see
## DiffMinimap).
func set_minimap_sources(tiles: Callable, overview: Callable,
		positions: Callable = Callable(), targets: Callable = Callable()) -> void:
	_view.set_minimap_sources(tiles, overview, positions, targets)


## Where `jump_to_change` finds change blocks (see DiffView.change_source).
func set_change_source(source: Callable) -> void:
	_view.change_source = source


## Where a moved line's other end is (see DiffView.moved_source).
func set_moved_source(source: Callable) -> void:
	_view.moved_source = source


## Shows the minimap's preview, or only its strip of change marks.
func set_minimap_enabled(value: bool) -> void:
	_view.set_minimap_enabled(value)
	update_options()


## Clears the diff and shows the empty state `placeholder` (a translation
## key) under icon `icon`; both are also used by later `clear()` calls.
func clear(placeholder: String = "", icon: StringName = &"") -> void:
	if not placeholder.is_empty():
		_placeholder = placeholder
		_placeholder_icon = icon if icon != &"" else &"TextFile"
	_hide_files()
	_info = {}
	_shown = ""
	_unsaved = false
	_read_only = ""
	_disk_bar.hide()
	_view.show_lines(0, 0, false)
	_show_code("")
	_show_path("", "", -1)
	_stats.text = ""
	_show_header_counts({})
	_show_whole_button(false, false)
	_options_button.hide()
	if is_file:
		_find_button.hide()
	_base_button.hide()
	_show_conflict_bar(0, PackedStringArray())
	_show_side_bar({}, PackedStringArray())
	_set_offered("none", PackedStringArray())
	_hide_images()
	_hide_markdown()
	_loading.hide_loading()
	_show_placeholder()


## Shows the files of the group's header or folder at `files`' cursor in
## place of the diff (`FilesPage`).
func show_files_of(files: FoldingFileList) -> void:
	if not shows_files():
		clear()
		if _files_page == null:
			_files_page = FilesPage.new()
			add_child(_files_page)
		_header_panel.hide()
		_stack.hide()
	_files_page.show_of(files)


## Whether a group's or a folder's files show instead of a diff.
func shows_files() -> bool:
	return _files_page != null and _files_page.visible


## The page of a group's or a folder's files, null before the first.
func files_page() -> FilesPage:
	return _files_page


## The header of the files shown (`src/ui 2 +3 −1`), "" for a diff (tests).
func files_text() -> String:
	return _files_page.header_text() if shows_files() else ""


func _hide_files() -> void:
	if shows_files():
		_files_page.hide()
		_header_panel.show()
		_stack.show()


## Clears the diff and shows nothing at all (no empty state).
func blank() -> void:
	clear()
	_hide_message()


func _show_placeholder() -> void:
	if _placeholder.is_empty():
		_hide_message()
	else:
		show_empty(_placeholder_icon, _placeholder)


## Shows a diff described by `info` (`state`, `path`, `kind`, `content`,
## `code`, `original_path`, `similarity`, `notes`, `additions`, `deletions`,
## `line_count`, `max_line`, `can_expand`, `whole`, sizes, `error`).
## No diff (`state` `none`) leaves a group's or a folder's files showing.
func show_info(info: Dictionary) -> void:
	var state: String = String(info.get("state", "none"))
	if state == "none" and shows_files():
		return
	_info = info.duplicate(true)
	if state == "none":
		clear()
		return
	_hide_files()
	var path: String = String(info["path"])
	var key: String = String(info["kind"]) + ":" + path
	var code: String = String(info.get("code", ""))
	_show_code(code)
	var decoded: String = String(info.get("decoded", ""))
	_decoded_tip = "" if decoded.is_empty() or String(info.get("kind", "")) not in ["head", "untracked", "amend"] \
			else tr("%s: tick the whole file in the list") % decoded
	_show_path(path, String(info.get("original_path", "")), int(info.get("similarity", -1)))
	var notes: PackedStringArray = info.get("notes", PackedStringArray())
	var translated_notes: PackedStringArray = PackedStringArray()
	for note: String in notes:
		translated_notes.append(tr(note))
	_stats.text = "  ·  ".join(translated_notes)
	_show_header_counts(info)
	_retry.hide()
	# A diff still loading keeps the picker it had (no flicker between files).
	if info.has("modes"):
		_set_offered(String(info.get("viewer", "none")), info["modes"])
	_show_options(info)
	match state:
		"loading":
			# An image's sides, read while its diff loads, show already
			# (the line along the top until the diff lands).
			if _viewer == "image" and info.has("image"):
				_hide_markdown()
				_loading.show_loading(false, tr("Updating…"))
				var keep_images: bool = key == _shown
				_shown = key
				_base_button.hide()
				_show_conflict_bar(0, PackedStringArray())
				_show_side_bar({}, PackedStringArray())
				_show_images(info.get("image", {}), keep_images, translated_notes)
				return
			if key != _shown and info.has("line_count"):
				# Loading again over its last diff, shown here for the first
				# time (a card come into view): that diff until the new one.
				_show_ready(info, key, code, notes, translated_notes)
				_loading.show_loading(false, tr("Updating…"))
				return
			_show_whole_button(false, false)
			if key != _shown:
				_view.show_lines(0, 0, false)
				_hide_images()
				_hide_markdown()
				_hide_message()
				_loading.show_loading(true, tr("Loading file…") if is_file else tr("Loading diff…"))
			else:
				_loading.show_loading(false, tr("Updating…"))
			return
		"error":
			_loading.hide_loading()
			var error: Dictionary = info.get("error", {})
			_view.show_lines(0, 0, false)
			_hide_images()
			_hide_markdown()
			_show_whole_button(false, false)
			_show_side_bar({}, PackedStringArray())
			show_message((tr("Cannot show this file.\n%s") if is_file else tr("Cannot show this diff.\n%s"))
					% tr(String(error.get("message", error.get("title", "")))))
			_retry.show()
			_options_button.hide()
			_set_offered("none", PackedStringArray())
			_shown = ""
			return
	_loading.hide_loading()
	_show_ready(info, key, code, notes, translated_notes)


## The diff `info` describes (keyed `key`), loaded: its lines, its
## pictures or its card.
func _show_ready(info: Dictionary, key: String, code: String, notes: PackedStringArray,
		translated_notes: PackedStringArray) -> void:
	var path: String = String(info["path"])
	var keep: bool = key == _shown
	_shown = key
	var whole: bool = bool(info.get("whole", false))
	_show_whole_button(bool(info.get("can_expand", false)) or whole, whole)
	_base_button.hide()
	_show_conflict_bar(0, PackedStringArray())
	_show_side_bar(info.get("conflict_bar", {}), info.get("side_names", PackedStringArray(["ours", "theirs"])))
	var content: String = String(info.get("content", "text"))
	_view.follows_names = content != "conflict" and not bool(info.get("interdiff", false))
	if not (showing_preview() and content == "text"):
		_hide_markdown()
	if _viewer == "image" and info.has("image") and content != "conflict":
		_show_images(info.get("image", {}), keep, translated_notes)
		return
	_hide_images()
	if bool(info.get("whitespace_only", false)):
		_view.show_lines(0, 0, false)
		_show_whole_button(false, false)
		_set_offered("none", PackedStringArray())
		show_card(tr("Only whitespace changed"),
				[["show_whitespace", tr("Show changes"), AppTheme.icon(&"TextFile")]], code)
		return
	match content:
		"conflict":
			_show_conflict(info, keep)
		"text", "combined", "empty" when bool(info.get("eol_only", false)) and not _eol_full.has(key):
			_show_eol_card(info, content, code)
		"text" when is_file and int(info["line_count"]) == 0:
			_hide_markdown()
			_view.show_lines(0, 0, false)
			show_empty(&"TextFile", "Empty file")
		"text", "combined":
			if showing_preview() and content == "text":
				_show_markdown(info.get("markdown", {}), keep)
				return
			_hide_message()
			_view.show_lines(int(info["line_count"]), int(info["max_line"]), keep,
					int(info.get("split_count", info["line_count"])))
		"binary":
			_view.show_lines(0, 0, false)
			show_message(tr("Binary file: %s → %s") % [
				_size_text(int(info["old_size"])), _size_text(int(info["new_size"]))])
		"too_large":
			_view.show_lines(0, 0, false)
			var large: String = "This image is large (more than %s)." if is_image_path(path) else "This diff is large (more than %s)."
			show_message(tr(large) % _size_text(int(info["bytes"])), true)
		"empty":
			# A rename or mode change: its file, once asked for, or a card
			# offering it.
			var can_show: bool = bool(info.get("can_expand", false)) or whole
			# Its file, or an empty one's line 1 to type in.
			if int(info.get("line_count", 0)) > 0:
				_hide_message()
				_view.show_lines(int(info["line_count"]), int(info["max_line"]), keep,
						int(info.get("split_count", info["line_count"])))
				return
			_view.show_lines(0, 0, false)
			if can_show:
				var title: String = tr(EMPTY_TITLES.get(code, "No changes")) if notes.is_empty() \
						else "\n".join(translated_notes)
				show_card(title, [["show_file", tr("Show file"), AppTheme.icon(&"TextFile")]], code)
				if _file_shown.has(key) and not whole:
					whole_file_requested.emit.call_deferred(true)
			elif _can_type():
				show_card(tr(EMPTY_TITLES.get(code, "Empty file")), [["edit_empty", tr("Edit"), AppTheme.icon(&"Pencil")]], code)
			elif notes.is_empty():
				show_empty(EMPTY_ICONS.get(code, &"TextFile"), EMPTY_TITLES.get(code, "No changes"))
			else:
				show_message("\n".join(translated_notes))


## Whether the shown file can be typed in.
func _can_type() -> bool:
	return _view.editor != null and (_view.editor.editable() or _view.editor.can_take())


## A conflicted file: its blocks (scrolled to the first one when it first
## shows), or the card of a conflict without blocks. Unsaved edits show as
## text even when no block is left in them.
func _show_conflict(info: Dictionary, keep: bool) -> void:
	var conflict: Dictionary = info.get("conflict", {})
	var kind: String = String(conflict.get("kind", ""))
	var blocks: int = int(conflict.get("blocks", 0))
	if kind in ["content", "add_add"] and (blocks > 0 or bool(info.get("edited", false))):
		_hide_message()
		_card.hide()
		_base_button.visible = true
		_base_button.disabled = not bool(conflict.get("has_base", false))
		_base_button.set_pressed_no_signal(bool(conflict.get("show_base", false)) and not _base_button.disabled)
		_base_button.tooltip_text = BASE_TIP if not _base_button.disabled \
				else "These conflict markers have no base; recreate them to see it"
		_view.show_lines(int(info["line_count"]), int(info["max_line"]), keep, int(info.get("split_count", info["line_count"])))
		_show_conflict_bar(blocks, info.get("side_names", PackedStringArray()), info.get("side_tips", PackedStringArray()))
		if not keep:
			var first: int = int(conflict.get("first_split_row" if _view.side_by_side else "first_row", -1))
			if first >= 0:
				_view.select_only(first)
		return
	_view.show_lines(0, 0, false)
	var names: PackedStringArray = info.get("side_names", PackedStringArray(["ours", "theirs"]))
	match kind:
		"modify_delete", "added_by_one":
			var choice: Array = _conflict_choice(kind, String(conflict.get("side", "")), names)
			var buttons: Array = (choice[1] as Array).duplicate()
			buttons.append(["show_changes", tr("Show changes"), AppTheme.icon(&"TextFile")])
			show_card(String(choice[0]), buttons, String(choice[2]))
			if _file_shown.has(_shown):
				conflict_changes_requested.emit.call_deferred(true)
		"both_deleted":
			show_card(tr("%s and %s both deleted or renamed it") % [names[0], names[1]],
					[["delete", "Delete it", AppTheme.icon(&"Remove")]], "D")
		"binary":
			show_card("Both changed this binary file",
					[["ours", tr("Use %s") % names[0], _side_dot(0)], ["theirs", tr("Use %s") % names[1], _side_dot(1)]], "U",
					[[names[0], int(conflict.get("ours_size", -1))], [names[1], int(conflict.get("theirs_size", -1))]])
			var image: Dictionary = info.get("image", {})
			if not image.is_empty() and not _too_large(image):
				if not keep:
					_preview.clear()
				var captions: PackedStringArray = PackedStringArray()
				for i: int in 2:
					var side_info: Dictionary = image.get("old" if i == 0 else "new", {})
					var width: int = int(side_info.get("width", -1))
					captions.append(names[i] if width < 0 else "%s  %d×%d" % [names[i], width, int(side_info.get("height", -1))])
				_preview.captions = captions
				_preview.show()
				_load_sides(_preview, image)
		_:
			show_message("No conflicts are left in this file; it is marked resolved.")


## The card of a conflict without blocks of `kind` (`modify_delete` or
## `added_by_one`) whose `side` (`ours`, `theirs`) deleted the file, or is the
## only one that has it: `[text, buttons, status code]`.
func _conflict_choice(kind: String, side: String, names: PackedStringArray) -> Array:
	var one: int = 0 if side == "ours" else 1
	var named: String = names[one]
	var unnamed: String = names[1 - one]
	if kind == "modify_delete":
		return [tr("%s deleted it · %s changed it") % [named, unnamed],
				[["keep", tr("Keep %s's version") % unnamed, _side_dot(1 - one)],
				["delete", tr("Delete it, as %s did") % named, _side_dot(one)]], "D"]
	return [tr("Only %s has it · %s probably renamed it") % [named, unnamed],
			[["keep", tr("Keep it"), _side_dot(one)], ["delete", tr("Delete it"), AppTheme.icon(&"Remove")]], "A"]


## An image diff: the viewer (fitted when the file first shows) with the
## sides' sizes in the header, or a message with Load when a side is
## past the size limit.
func _show_images(image: Dictionary, keep: bool, notes: PackedStringArray) -> void:
	_view.show_lines(0, 0, false)
	_view.hide()
	_show_whole_button(false, false)
	_show_header_counts({})
	_image_info = image
	_image_notes = notes
	_update_image_stats()
	if _too_large(image):
		_image_view.hide()
		_image_view.clear()
		var largest: int = maxi(int((image["old"] as Dictionary).get("size", -1)), int((image["new"] as Dictionary).get("size", -1)))
		show_message(tr("This image is large (%s).") % _size_text(largest), true)
		return
	_hide_message()
	if not keep:
		_image_view.clear()
	_image_view.mode = _mode
	_image_view.captions = PackedStringArray([tr("Old"), tr("New")])
	_image_view.show()
	_load_sides(_image_view, image)


func _update_image_stats() -> void:
	var stats: PackedStringArray = _image_notes.duplicate()
	var text: String = image_stats(_image_info, _decoded_sizes)
	if not text.is_empty():
		stats.append(text)
	_stats.text = "  ·  ".join(stats)
	_update_same_pixels()


## Same pixels shows once both sides of the image shown decoded to the same
## size and pixels: never for a side that did not decode in full.
func _update_same_pixels() -> void:
	var hashes: PackedStringArray = PackedStringArray()
	for key: String in ["old", "new"]:
		var side: Dictionary = _image_info.get(key, {})
		var id: String = String(side.get("id", ""))
		if String(side.get("state", "")) == "image" and _pixel_hashes.has(id):
			hashes.append(_pixel_hashes[id])
	_same_pixels.visible = hashes.size() == 2 and hashes[0] == hashes[1]
	_same_pixels.text = tr("Same pixels")
	_same_pixels.tooltip_text = tr("Only the file's bytes changed: the pixels are the same")


## A digest of `image`'s size and pixels as 8-bit RGBA, so a re-encode
## that only changes the colour type (RGB to opaque RGBA, a palette) hashes
## the same. Run on a worker thread, on the full-resolution image.
static func pixel_hash(image: Image) -> String:
	var rgba: Image = image
	if image.get_format() != Image.FORMAT_RGBA8 or image.has_mipmaps():
		rgba = image.duplicate() as Image
		rgba.clear_mipmaps()
		rgba.convert(Image.FORMAT_RGBA8)
	var context: HashingContext = HashingContext.new()
	context.start(HashingContext.HASH_SHA256)
	context.update(var_to_bytes(rgba.get_size()))
	context.update(rgba.get_data())
	return context.finish().hex_encode()


func _hide_images() -> void:
	_image_info = {}
	_same_pixels.hide()
	_view.show()
	if _image_view.visible:
		_image_view.hide()
		_image_view.clear()
	_preview.hide()


## A Markdown file's Preview: its blocks, or why there are none.
func _show_markdown(markdown: Dictionary, keep: bool) -> void:
	_view.show_lines(0, 0, false)
	var whole: bool = bool(_info.get("whole", false))
	_show_whole_button(bool(markdown.get("can_expand", false)) or whole, whole)
	if markdown.is_empty() or bool(markdown.get("too_large", false)) or int(markdown.get("blocks", 0)) == 0:
		_show_whole_button(false, false)
		_hide_markdown()
		_view.hide()
		if markdown.is_empty():
			show_message(tr("Cannot preview this file."))
		elif bool(markdown.get("too_large", false)):
			show_message(tr("This file is too large to preview (more than %s).") % _size_text(int(markdown.get("limit", -1))))
		else:
			show_empty(&"TextFile", "Nothing to preview")
		return
	_hide_message()
	_view.hide()
	_markdown.show()
	_markdown.show_blocks(int(markdown["blocks"]), markdown.get("changes", PackedInt64Array()), keep,
			bool(markdown.get("images_ready", true)))


func _hide_markdown() -> void:
	if _markdown.visible:
		_markdown.hide()
		_markdown.clear()
	_view.show()


## Whether `path` has an extension the image viewer shows.
static func is_image_path(path: String) -> bool:
	return path.get_extension().to_lower() in ["png", "jpg", "jpeg", "webp", "bmp", "tga", "svg"]


static func _too_large(image: Dictionary) -> bool:
	for key: String in ["old", "new"]:
		if String((image.get(key, {}) as Dictionary).get("state", "")) == "too_large":
			return true
	return false


## The header's sizes of an image diff: `512×512 → 640×480 · 12 KB → 14 KB`,
## one value where both sides match or only one exists. `decoded` gives the
## size of an image the header did not know (an SVG's), by side `id`.
static func image_stats(image: Dictionary, decoded: Dictionary[String, Vector2] = {}) -> String:
	var dims: PackedStringArray = PackedStringArray()
	var sizes: PackedStringArray = PackedStringArray()
	for key: String in ["old", "new"]:
		var side: Dictionary = image.get(key, {})
		if String(side.get("state", "missing")) == "missing":
			continue
		var width: int = int(side.get("width", -1))
		var height: int = int(side.get("height", -1))
		var known: Vector2 = decoded.get(String(side.get("id", "")), Vector2.ZERO)
		if width < 0 and known != Vector2.ZERO:
			width = roundi(known.x)
			height = roundi(known.y)
		dims.append("%d×%d" % [width, height] if width >= 0 else "?")
		sizes.append(_size_text(int(side.get("size", -1))))
	var parts: PackedStringArray = PackedStringArray()
	for values: PackedStringArray in [dims, sizes]:
		if values.size() == 2 and values[0] == values[1]:
			values.resize(1)
		if not values.is_empty() and not values.has("?"):
			parts.append(" → ".join(values))
	return "  ·  ".join(parts)


## Shows `image`'s sides in `target`: from the cache, else decoded on a worker
## thread (the side's place stays empty meanwhile); sides that cannot show
## get a message.
func _load_sides(target: ImageDiffView, image: Dictionary) -> void:
	var format: String = String(image.get("format", ""))
	for side: int in 2:
		var key: String = "old" if side == ImageDiffView.OLD else "new"
		var info: Dictionary = image.get(key, {})
		var id: String = String(info.get("id", ""))
		var width: int = int(info.get("width", -1))
		var dims: Vector2 = Vector2(width, int(info.get("height", -1))) if width > 0 else Vector2.ZERO
		match String(info.get("state", "missing")):
			"image":
				if target.ids[side] == id:
					continue
				target.ids[side] = id
				if _cache.has(id):
					_touch(id)
					target.set_side(side, _cache[id][0], _cache[id][1])
					continue
				target.set_side(side, null, dims)
				var bytes: PackedByteArray = PackedByteArray()
				if _image_source.is_valid():
					bytes = (_image_source.call(key) as Dictionary).get("bytes", PackedByteArray())
				var token: int = _next_token
				_next_token += 1
				_pending[token] = [target, side, id]
				_tasks[token] = WorkerThreadPool.add_task(_decode_task.bind(token, bytes, format), false, "Decode image")
			"too_many_pixels":
				target.ids[side] = ""
				target.set_side(side, null, Vector2.ZERO, tr("Too large to preview (%d×%d)") % [int(dims.x), int(dims.y)])
			"unreadable":
				target.ids[side] = ""
				target.set_side(side, null, Vector2.ZERO, tr("Cannot preview this image"))
			_:
				target.ids[side] = ""
				target.set_side(side, null)
	_sharpen(target)


## On a worker thread: the image (an SVG rendered sharper, for zooming in)
## and its size at 100%. A large one also gets a preview at most
## PREVIEW_SIDE wide or tall, with mipmaps, which shows first: the full
## image uploads only once zoomed in past it.
func _decode_task(token: int, bytes: PackedByteArray, format: String) -> void:
	var image: Image = ImageDiffView.decode(bytes, format)
	var logical: Vector2 = Vector2(image.get_size()) if image != null else Vector2.ZERO
	if image != null and format == "svg":
		var longest: float = maxf(logical.x, logical.y)
		var svg_scale: float = clampf(SVG_MAX_SIDE / longest, 1.0, SVG_SCALE) if longest > 0.0 else 1.0
		if svg_scale > 1.0:
			var sharp: Image = ImageDiffView.decode(bytes, format, svg_scale)
			if sharp != null:
				image = sharp
	# Before the preview is cut from it: the full-resolution pixels.
	var pixels: String = pixel_hash(image) if image != null else ""
	var preview: Image = image
	var full: Image = null
	if image != null and maxi(image.get_width(), image.get_height()) > PREVIEW_SIDE:
		full = image
		preview = image.duplicate() as Image
		while maxi(preview.get_width(), preview.get_height()) > PREVIEW_SIDE * 2:
			preview.shrink_x2()
		var longest_side: int = maxi(preview.get_width(), preview.get_height())
		if longest_side > PREVIEW_SIDE:
			var ratio: float = float(PREVIEW_SIDE) / longest_side
			preview.resize(maxi(1, roundi(preview.get_width() * ratio)), maxi(1, roundi(preview.get_height() * ratio)),
					Image.INTERPOLATE_BILINEAR)
	if preview != null:
		preview.generate_mipmaps()
	_arrived.call_deferred(token, preview, full, logical, pixels)


func _arrived(token: int, preview: Image, full: Image, logical: Vector2, pixels: String) -> void:
	if _tasks.has(token):
		WorkerThreadPool.wait_for_task_completion(_tasks[token])
		_tasks.erase(token)
	var job: Array = _pending.get(token, [])
	_pending.erase(token)
	if job.is_empty():
		return
	if not pixels.is_empty():
		_pixel_hashes[String(job[2])] = pixels
		if _pixel_hashes.size() > IMAGE_CACHE * 4:
			_pixel_hashes.erase(_pixel_hashes.keys()[0])
		_update_same_pixels()
	if preview == null:
		var target: ImageDiffView = job[0]
		if target.ids[job[1]] == job[2]:
			target.set_side(job[1], null, Vector2.ZERO, tr("Cannot preview this image"))
		return
	_uploads.append([job[0], job[1], job[2], preview, full, logical])
	set_process(true)


## Uploads one decoded image a frame (each takes milliseconds on the main
## thread), dropping those no longer shown.
func _process(_delta: float) -> void:
	while not _uploads.is_empty():
		var upload: Array = _uploads.pop_front()
		var target: ImageDiffView = upload[0]
		var side: int = upload[1]
		var id: String = upload[2]
		var image: Image = upload[3]
		var full: Image = upload[4]
		var logical: Vector2 = upload[5]
		if not is_instance_valid(target) or target.ids[side] != id:
			continue
		var texture: ImageTexture = ImageTexture.create_from_image(image)
		if full != null:
			_full[id] = full
			_touch_full(id)
		var preview: bool = full != null or (_full.has(id) and image != _full[id])
		_cache[id] = [texture, logical, preview]
		_touch(id)
		if not _decoded_sizes.has(id):
			_decoded_sizes[id] = logical
			if _decoded_sizes.size() > IMAGE_CACHE * 4:
				_decoded_sizes.erase(_decoded_sizes.keys()[0])
			if not _image_info.is_empty():
				_update_image_stats()
		target.set_side(side, texture, logical)
		_sharpen(target)
		return
	set_process(false)


## Queues the full image of a side showing its preview once `target` shows
## it larger than the preview.
func _sharpen(target: ImageDiffView) -> void:
	for side: int in 2:
		var id: String = target.ids[side]
		if not _cache.has(id) or not bool(_cache[id][2]) or not _full.has(id) or target.texture(side) == null:
			continue
		var logical: Vector2 = _cache[id][1]
		var shown: float = target.scale_shown() * maxf(logical.x, logical.y) * get_viewport().get_final_transform().get_scale().x
		var texture: Texture2D = target.texture(side)
		if shown <= maxf(texture.get_width(), texture.get_height()) * 1.01:
			continue
		var queued: bool = false
		for upload: Array in _uploads:
			queued = queued or (upload[2] == id and upload[3] == _full[id])
		if not queued:
			_uploads.append([target, side, id, _full[id], null, logical])
			set_process(true)


## Marks the full image `id` as just used, keeping FULL_IMAGES of them.
func _touch_full(id: String) -> void:
	var at: int = _full_order.find(id)
	if at >= 0:
		_full_order.remove_at(at)
	_full_order.append(id)
	while _full_order.size() > FULL_IMAGES:
		_full.erase(_full_order[0])
		_full_order.remove_at(0)


## Marks `id` as just used, dropping the oldest images past IMAGE_CACHE.
func _touch(id: String) -> void:
	var at: int = _cache_order.find(id)
	if at >= 0:
		_cache_order.remove_at(at)
	_cache_order.append(id)
	while _cache_order.size() > IMAGE_CACHE:
		_cache.erase(_cache_order[0])
		_cache_order.remove_at(0)


## The image viewer's context menu over `side` (OLD or NEW) at `at`: Open.
func _show_image_menu(side: int, at: Vector2) -> void:
	_image_menu_side = "old" if side == ImageDiffView.OLD else "new"
	var why: String = ActionRegistry.gated(&"diff.open_file")
	_image_menu.open([ActionMenu.item(tr("Open"), func() -> void: open_side_requested.emit(_image_menu_side),
		&"ExternalLink", not why.is_empty(), why)], _image_view.get_screen_position() + at)


## The image viewer's context menu (for tests).
func image_menu() -> ActionMenu:
	return _image_menu


## The path of the file shown (worktree-relative), or "".
func shown_path() -> String:
	return String(_path_shown[0])


## The image viewer on screen with images to zoom, or null (the zoom actions
## act on it).
## Whether code is on screen: a text diff or the Markdown preview (the zoom
## actions size it).
func shows_code() -> bool:
	if not is_visible_in_tree():
		return false
	return (_view.is_visible_in_tree() and _view.row_count() > 0) or (showing_preview() and _markdown.is_visible_in_tree())


func zoomable_images() -> ImageDiffView:
	if not _image_view.is_visible_in_tree() or not _image_view.zoom_bar().visible:
		return null
	return _image_view


## A side's colour as the resolver's buttons show it (0 ours, 1 theirs).
func _side_dot(side: int) -> Texture2D:
	return AppTheme.dot(get_theme_color(&"ours_mark" if side == 0 else &"theirs_mark", DiffView.DIFF_THEME_TYPE))


## The card of a diff whose only changes are its endings, its final
## newline, its byte order mark or its encoding, with Show diff (when there
## are lines to show) and, on the working copy in Changes, Restore BOM and
## Restore line endings.
func _show_eol_card(info: Dictionary, content: String, code: String) -> void:
	_view.show_lines(0, 0, false)
	_show_whole_button(false, false)
	_set_offered("none", PackedStringArray())
	var buttons: Array = []
	if content != "empty":
		buttons.append(["eol_show_diff", tr("Show diff"), AppTheme.icon(&"TextFile")])
	if String(info.get("kind", "")) == "head":
		var endings: Dictionary = info.get("endings", {})
		if not endings.is_empty() or not String(info.get("final_newline", "")).is_empty():
			buttons.push_front(["eol_restore", tr("Restore line endings"), AppTheme.icon(&"Undo")])
		if not String(info.get("bom", "")).is_empty():
			buttons.push_front(["bom_restore", tr("Restore BOM"), AppTheme.icon(&"Undo")])
	show_card(eol_card_text(info), buttons, code)


## The card's text: each change on a line of its own.
static func eol_card_text(info: Dictionary) -> String:
	var endings: Dictionary = info.get("endings", {})
	var parts: PackedStringArray = PackedStringArray()
	if not String(info.get("bom", "")).is_empty():
		parts.append(DiffView.bom_label(String(info["bom"])))
	if info.has("encoding"):
		parts.append(DiffView.encoding_label(info["encoding"]))
	if not endings.is_empty():
		parts.append(DiffView.endings_label(endings))
	match String(info.get("final_newline", "")):
		"added":
			parts.append(TranslationServer.translate("Newline added at the end"))
		"removed":
			parts.append(TranslationServer.translate("Newline removed from the end"))
	return "\n".join(parts)


func _on_card_action(id: String) -> void:
	if id == "eol_show_diff" and not _shown.is_empty():
		_eol_full[_shown] = true
		show_info(_info)
	elif id == "show_file" and not _shown.is_empty():
		_file_shown[_shown] = true
		whole_file_requested.emit(true)
	elif id == "show_changes" and not _shown.is_empty():
		_file_shown[_shown] = true
		conflict_changes_requested.emit(true)
	elif id == "show_whitespace" and not _shown.is_empty():
		whitespace_shown_requested.emit()


## A card of All files mode that shows no diff: its file's header from
## `info` (`path`, `original_path`, `code`) over `text` with `buttons` (as
## `show_card`), such as a conflicted file's.
func show_placeholder_card(info: Dictionary, text: String, buttons: Array) -> void:
	_info = info.duplicate(true)
	var code: String = String(info.get("code", ""))
	_show_code(code)
	_show_path(String(info.get("path", "")), String(info.get("original_path", "")), -1)
	_stats.text = ""
	_show_header_counts({})
	_retry.hide()
	_set_offered("none", PackedStringArray())
	_show_whole_button(false, false)
	_base_button.hide()
	_show_conflict_bar(0, PackedStringArray())
	_show_side_bar({}, PackedStringArray())
	_view.show_lines(0, 0, false)
	_hide_images()
	_hide_markdown()
	_loading.hide_loading()
	_shown = "placeholder:" + String(info.get("path", ""))
	show_card(text, buttons, code)


## A message with buttons (`[id, label, icon]`) that emit `card_action`, over
## the status icon of `code` and, for a binary file, `sizes` as
## `[side name, bytes]` rows.
func show_card(text: String, buttons: Array, code: String = "U", sizes: Array = []) -> void:
	show_message(text)
	for child: Node in _card.get_children():
		_card.remove_child(child)
		child.queue_free()
	for button_info: Array in buttons:
		var button: Button = Button.new()
		button.text = String(button_info[1])
		button.icon = button_info[2] as Texture2D
		var id: String = String(button_info[0])
		button.pressed.connect(func() -> void: card_action.emit(id))
		_card.add_child(button)
	_card.show()
	var side: float = float(get_theme_constant(&"card_icon_size", DiffView.DIFF_THEME_TYPE))
	_card_icon.custom_minimum_size = Vector2(side, side)
	_card_icon.texture = FileRowPainter.code_icon(code)
	_card_icon.self_modulate = FileRowPainter.code_color(self, code)
	_card_icon.show()
	for child: Node in _card_table.get_children():
		_card_table.remove_child(child)
		child.queue_free()
	for i: int in sizes.size():
		var swatch: TextureRect = TextureRect.new()
		swatch.texture = AppTheme.swatch(get_theme_color(&"ours_mark" if i == 0 else &"theirs_mark", DiffView.DIFF_THEME_TYPE))
		swatch.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
		_card_table.add_child(swatch)
		var side_label: Label = Label.new()
		side_label.text = String(sizes[i][0])
		_card_table.add_child(side_label)
		var size_label: Label = Label.new()
		size_label.theme_type_variation = &"DimLabel"
		size_label.text = _size_text(int(sizes[i][1]))
		size_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		_card_table.add_child(size_label)
	_card_table.visible = not sizes.is_empty()


## The card's button labels (for tests).
func card_buttons() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	if _card.visible and _message.visible:
		for child: Node in _card.get_children():
			out.append((child as Button).text)
	return out


## The Show base toggle (for tests).
func base_button() -> Button:
	return _base_button


## The options button shows on every diff but an image's; the whitespace
## chip is greyed where hiding does not apply.
func _show_options(info: Dictionary) -> void:
	_whitespace_reason = whitespace_reason(info)
	_options_button.visible = _viewer != "image" and String(info.get("viewer", "")) != "image" \
			and String(info.get("state", "none")) not in ["none", "error"]
	if is_file:
		_find_button.visible = _options_button.visible
		# Find works on the text, not on the document drawn; the button keeps
		# its place so the mode picker does not move.
		_find_button.disabled = showing_preview()
	update_options()


## Why the diff of `info` cannot hide its whitespace changes (a key), or ""
## when it can: only read-only diffs of a commit or the working copy do
## (`whitespace_toggle`), on a modified text file.
static func whitespace_reason(info: Dictionary) -> String:
	var kind: String = String(info.get("kind", ""))
	var content: String = String(info.get("content", "text"))
	if not bool(info.get("whitespace_toggle", false)):
		if content == "conflict" or kind == "conflict_side":
			return WHITESPACE_RESOLVER
		if bool(info.get("interdiff", false)):
			return WHITESPACE_VERSIONS
		return WHITESPACE_CHANGES
	if String(info.get("code", "")) in ["A", "D"]:
		return WHITESPACE_MODIFIED
	if content not in ["text", "empty"]:
		return WHITESPACE_TEXT
	return ""


## The options button (for tests).
func options_button() -> Button:
	return _options_button


## The options popover (for tests).
func options_popover() -> OptionsPopover:
	return _options


## The options button's badge (for tests).
func options_badge() -> CountBadge:
	return _options_badge


## The Same pixels chip (for tests).
func same_pixels_chip() -> Label:
	return _same_pixels


func _show_whole_button(shown: bool, pressed: bool) -> void:
	# A file of the Files view is always whole.
	_whole_button.visible = shown and not is_file
	_whole_button.set_pressed_no_signal(pressed)
	var tip: String = tr("Show only the changes") if pressed else tr("Show the whole file")
	_whole_button.tooltip_text = TooltipCard.text_for(tip, Actions.shortcut_text(&"diff.toggle_whole_file"))


func show_message(text: String, offer_full: bool = false) -> void:
	_empty.hide()
	_message_label.text = text
	_fit_message()
	_load_button.visible = offer_full
	_retry.hide()
	_card.hide()
	_preview.hide()
	_card_icon.hide()
	_card_table.hide()
	_message.show()


## The message as wide as its longest line, at most the pane's width less a
## line's height on each side; past that it wraps (a long path anywhere).
func _fit_message() -> void:
	var font: Font = _message_label.get_theme_font(&"font")
	var font_size: int = _message_label.get_theme_font_size(&"font_size")
	# The label shows its text translated.
	var shown: String = _message_label.atr(_message_label.text)
	var natural: float = font.get_multiline_string_size(shown, HORIZONTAL_ALIGNMENT_LEFT, -1.0, font_size).x
	var room: float = _message.size.x - 2.0 * font.get_height(font_size)
	# Before the pane has a width, the message keeps its own.
	_message_label.custom_minimum_size.x = ceilf(minf(natural, room) if room > 0.0 else natural)


## Shows the compact empty state `heading` (a translation key) under icon
## `icon_name`, in place of the message.
func show_empty(icon_name: StringName, heading: String) -> void:
	_message.hide()
	_empty.show_compact(icon_name, heading)
	_empty.show()


func _hide_message() -> void:
	_message.hide()
	_empty.hide()


## The diff's loading indicator (smoke tests and screenshots).
func loading_indicator() -> LoadingIndicator:
	return _loading


func message_text() -> String:
	if _empty.visible:
		return _empty.title()
	return _message_label.text if _message.visible else ""


## The empty state shown without a diff (smoke tests).
func empty_state() -> EmptyState:
	return _empty


## The status icon of `code` ("A", "M", ...), tinted like the file lists'.
func _show_code(code: String) -> void:
	_code = code
	_status_icon.texture = FileRowPainter.code_icon(code)
	_status_icon.visible = _status_icon.texture != null
	_status_icon.self_modulate = FileRowPainter.code_color(self, code)
	_status_icon.tooltip_text = FileRowPainter.code_name(code)


## Status code of the diff shown ("A", "M", ...), or "".
func status_code() -> String:
	return _code


## `+12` and `−3` in `added` and `removed`; a zero count is left out (`+12`
## alone), and both hide while both are zero.
static func show_counts(added: Label, removed: Label, additions: int, deletions: int) -> void:
	added.text = "+%d" % additions
	removed.text = "−%d" % deletions
	added.visible = additions > 0
	removed.visible = deletions > 0
	added.get_parent().visible = additions > 0 or deletions > 0


## The counts `added` and `removed` show, as `+12 −3`, `+12` or "".
static func shown_counts(added: Label, removed: Label) -> String:
	var parts: PackedStringArray = PackedStringArray()
	if added.get_parent().visible:
		for label: Label in [added, removed]:
			if label.visible:
				parts.append(label.text)
	return " ".join(parts)


## The counts shown: `+12 −3` (lines alone), `+1 −1 lines | +12 −3 words`,
## `~+40 −12 words`, or "".
func counts_text() -> String:
	var parts: PackedStringArray = PackedStringArray()
	var lines: String = shown_counts(_added, _removed)
	if not lines.is_empty():
		parts.append(lines + (" " + _lines_unit.text if _lines_unit.visible else ""))
	for unit: StringName in COUNT_UNITS:
		var group: Dictionary = _count_groups[unit]
		var labels: Array[Label] = [group.added, group.removed, group.unit]
		var shown: PackedStringArray = PackedStringArray()
		for label: Label in labels:
			if label.visible:
				shown.append(label.text)
		if not shown.is_empty():
			parts.append(" ".join(shown))
	return " | ".join(parts)


## Adds the unit after the line counts and, for words and characters, a
## divider and their `+N −M unit` labels to the header's counts.
func _build_count_groups() -> void:
	_lines_unit.theme_type_variation = &"DimLabel"
	_lines_unit.hide()
	_counts.add_child(_lines_unit)
	_counts.mouse_filter = Control.MOUSE_FILTER_PASS
	for unit: StringName in COUNT_UNITS:
		var divider: VSeparator = VSeparator.new()
		divider.theme_type_variation = &"CountDivider"
		var added: Label = Label.new()
		added.theme_type_variation = &"StatAdded"
		var removed: Label = Label.new()
		removed.theme_type_variation = &"StatRemoved"
		var unit_label: Label = Label.new()
		unit_label.theme_type_variation = &"DimLabel"
		for node: Control in [divider, added, removed, unit_label]:
			node.hide()
			_counts.add_child(node)
		_count_groups[unit] = {"divider": divider, "added": added, "removed": removed, "unit": unit_label}


## The header's counts from `info`: its lines when `count_lines` (unit-less
## alone, `lines` beside other counts), then its `words` and `chars`
## (`{added, removed, estimate}`) when counted, each after a divider; an
## estimate starts with `~`. The tooltip spells them out.
func _show_header_counts(info: Dictionary) -> void:
	var lines_on: bool = bool(info.get("count_lines", true))
	var additions: int = int(info.get("additions", 0)) if lines_on else 0
	var deletions: int = int(info.get("deletions", 0)) if lines_on else 0
	show_counts(_added, _removed, additions, deletions)
	var lines_shown: bool = additions > 0 or deletions > 0
	var tips: PackedStringArray = PackedStringArray()
	if lines_shown:
		tips.append(tr("Lines: +%d −%d") % [additions, deletions])
	var before: bool = lines_shown
	var others: bool = false
	var estimate: bool = false
	for unit: StringName in COUNT_UNITS:
		var group: Dictionary = _count_groups[unit]
		var count: Dictionary = info.get(String(unit), {})
		var shown: bool = not count.is_empty()
		var added: int = int(count.get("added", 0))
		var removed: int = int(count.get("removed", 0))
		var rough: bool = bool(count.get("estimate", false))
		var added_label: Label = group.added
		var removed_label: Label = group.removed
		var unit_label: Label = group.unit
		(group.divider as Control).visible = shown and before
		added_label.text = ("~" if rough else "") + "+%d" % added
		removed_label.text = ("~" if rough and added == 0 else "") + "−%d" % removed
		added_label.visible = shown and (added > 0 or removed == 0)
		removed_label.visible = shown and removed > 0
		if added == 0 and removed == 0:
			added_label.text = "0"
		unit_label.text = tr("words") if unit == &"words" else tr("chars")
		unit_label.visible = shown
		if shown:
			before = true
			others = true
			estimate = estimate or rough
			var line: String = tr("Words: +%d −%d") if unit == &"words" else tr("Characters: +%d −%d")
			tips.append(line % [added, removed])
	_lines_unit.text = tr("lines")
	_lines_unit.visible = lines_shown and others
	_counts.visible = before
	if estimate:
		tips.append(tr("~ Estimated: part of the change was too large to compare word by word"))
	_counts.tooltip_text = "\n".join(tips)
	# The first group stays; the unit after the lines and the groups after
	# the first give way when the header is narrow.
	_count_extras.clear()
	var first: bool = not lines_shown
	for unit: StringName in COUNT_UNITS:
		var group: Dictionary = _count_groups[unit]
		if not (group.unit as Control).visible:
			continue
		if first:
			first = false
			continue
		for key: String in ["divider", "added", "removed", "unit"]:
			var node: Control = group[key]
			_count_extras[node] = node.visible
	if _lines_unit.visible:
		_count_extras[_lines_unit] = true
	_fit_counts()


## Hides the counts after the first group while the path has less than
## `PATH_ROOM` left (as when the header is wider than its pane), and shows
## them again once they fit with that room to spare.
func _fit_counts() -> void:
	var width: float = 0.0
	var gap: float = float(_counts.get_theme_constant(&"separation"))
	for node: Control in _count_extras:
		if _count_extras[node]:
			width += node.get_combined_minimum_size().x + gap
	var laid_out: bool = _path.size.x > 0.0 or (_path.get_parent() as Control).size.x > 0.0
	if laid_out and _count_room and width > 0.0 and _path.size.x < PATH_ROOM:
		_count_room = false
	elif not _count_room and _path.size.x >= width + PATH_ROOM:
		_count_room = true
	for node: Control in _count_extras:
		node.visible = _count_extras[node] and _count_room


## The header's path as shown, such as `docs/a.md → docs/b.md`.
func path_text() -> String:
	return _path.get_parsed_text()


## The header path's tooltip (smoke tests).
func path_tooltip() -> String:
	return _path.tooltip_text


## Writes the path and keeps its tooltip.
func _show_path(path: String, original: String, similarity: int) -> void:
	_write_path(path, original, similarity)
	_path_tip = _path.tooltip_text


## `path` with everything before the file name muted; a rename or copy shows
## both full paths, `src/util.rs → lib/util.rs`, folders cut from the left
## when narrow (`FileRowPainter.header_path`). The tooltip says where a
## renamed or copied file came from and how similar it is.
func _write_path(path: String, original: String, similarity: int) -> void:
	_path_links.clear()
	if path != String(_path_shown[0]):
		OpenWith.prefetch(OpenWith.absolute(self, path))
	_path_shown = [path, original, similarity]
	if is_file:
		_versioned_path.show_path(path)
		_versioned_path.path.tooltip_text = path
		_mark_file_path(path)
		return
	_path.clear()
	if bool(_info.get("message", false)):
		# Compare's Versions mode: an edited commit's message, not a file.
		_path.add_text(tr("Message"))
		_path.tooltip_text = tr("The commit message changed")
		return
	_path.tooltip_text = path
	var font: Font = _path.get_theme_font(&"normal_font")
	var font_size: int = _path.get_theme_font_size(&"normal_font_size")
	var measure: Callable = func(text: String) -> float:
		return font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
	var dot: float = FileRowPainter.unsaved_dot_size(font_size)
	var room: float = _path.size.x - 2.0 - (dot * 2.0 if _unsaved else 0.0)
	var parts: PackedStringArray = FileRowPainter.header_path(path, original, room, measure)
	_path.push_color(FileRowPainter.dir_color(self))
	# Each folder of the (new) path is a link, one cut short too.
	var folders: Array[PackedStringArray] = []
	if path_links:
		folders = FileRowPainter.lead_folders(parts[0], path)
	var linked: int = 0
	for folder: PackedStringArray in folders:
		linked += folder[0].length()
	var drawn: String = parts[0].left(parts[0].length() - linked)
	_path.add_text(drawn)
	for folder: PackedStringArray in folders:
		var from: float = measure.call(drawn)
		drawn += folder[0]
		_path_links[folder[1]] = Vector2(from, float(measure.call(drawn)))
		_path.push_meta(folder[1])
		_path.add_text(folder[0])
		_path.pop()
	_path.pop()
	if not path.is_empty() and path_links:
		_path_links[path] = Vector2(float(measure.call(drawn)), float(measure.call(drawn + parts[1])))
		_path.push_meta(path)
		_path.add_text(parts[1])
		_path.pop()
	else:
		_path.add_text(parts[1])
	if _unsaved and not path.is_empty():
		_path.add_text(" ")
		_path.add_image(AppTheme.dot(get_theme_color(&"unsaved_color", FileRowPainter.THEME_TYPE)),
				int(dot * 1.5), int(dot * 2.0))
	var tip: String = FileRowPainter.rename_tip({"path": path, "original_path": original, "code": _code,
			"similarity": similarity})
	if not tip.is_empty():
		_path.tooltip_text = "%s\n%s" % [path, tip]
	if _unsaved and not path.is_empty():
		_path.tooltip_text += "\n" + tr("Unsaved edits")
	if not _decoded_tip.is_empty():
		_path.tooltip_text += "\n" + _decoded_tip


func _apply_theme() -> void:
	var icon_size: float = float(get_theme_constant(&"icon_size", FileRowPainter.THEME_TYPE))
	_status_icon.custom_minimum_size = Vector2(icon_size, icon_size)
	_layout_gap.custom_minimum_size.x = float(get_theme_constant(&"layout_gap", &"DiffHeader"))
	# As tall as its icon buttons even when none shows, so hiding the picker
	# does not move the lines.
	(_switch.get_parent() as Control).custom_minimum_size.y = _whole_button.get_combined_minimum_size().y
	_columns.custom_minimum_size.y = _view.row_height() + 4.0
	var preview_height: float = float(get_theme_constant(&"card_preview_height", ImageDiffView.THEME_TYPE))
	_preview.custom_minimum_size = Vector2(preview_height * 2.4, preview_height)
	_show_code(_code)
	var side: float = float(get_theme_font_size(&"font_size", &"Label")) + 2.0
	_disk_icon.custom_minimum_size = Vector2(side, side)
	_disk_icon.texture = AppTheme.icon(&"StatusWarning")
	_disk_icon.self_modulate = get_theme_color(&"warning_color", &"DiskChangedBar")
	for button: Button in _disk_buttons:
		button.icon = AppTheme.icon(button.get_meta(&"icon") as StringName)
	# Wide enough for "12 conflicts", so stepping does not move the buttons.
	_block_position.custom_minimum_size.x = _block_position.get_theme_font(&"font").get_string_size(
			tr("%d conflicts") % 12, HORIZONTAL_ALIGNMENT_LEFT, -1, _block_position.get_theme_font_size(&"font_size")).x
	if _blocks > 0:
		_show_conflict_bar(_blocks, PackedStringArray([_legend[0].text, _legend[1].text]))
	# Not sized to its text, so a long path can't widen the panel: one line.
	var font: Font = get_theme_font(&"normal_font", &"RichTextLabel")
	_path.custom_minimum_size.y = font.get_height(get_theme_font_size(&"normal_font_size", &"RichTextLabel"))
	_show_path(_path_shown[0], _path_shown[1], _path_shown[2])
	if is_card:
		# Level with the file list's header, the row centred in it.
		_header_panel.custom_minimum_size.y = float(get_theme_constant(&"height", ListHeader.THEME_TYPE))
		_view.bottom_padding = card_bar_room()
		show_collapsed(_collapsed)


static func _size_text(bytes: int) -> String:
	if bytes < 0:
		return TranslationServer.translate(&"none")
	return String.humanize_size(bytes)
