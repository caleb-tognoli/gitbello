class_name StatusMarker
extends RefCounted
## The one marker vocabulary of worktrees and repositories (UX.md Status
## markers), trailing the name on repo tabs, worktree chips, the worktree list
## and Home. Highest first: a missing folder, a conflict or operation (in the
## conflict colour), unsaved edits (a dot in the accent colour), a lock,
## changed files (a dot), finished work (a muted merge icon). A repository's
## tab shows only a conflict, unsaved edits or changed files, its Home row
## no unsaved edits.

const THEME_TYPE: StringName = &"StatusMarker"
const MISSING: StringName = &"StatusWarning"
const CONFLICT: StringName = &"GitConflict"
## Unsaved edits: a dot, not an icon.
const UNSAVED: StringName = &"unsaved"
const LOCKED: StringName = &"Lock"
## Changed files: a dot, not an icon.
const CHANGES: StringName = &"dot"
const FINISHED: StringName = &"GitMerge"


## The marker of a `RepoSession.worktrees()` row, or `&""`.
static func of_worktree(wt: Dictionary) -> StringName:
	if bool(wt.get("prunable", false)):
		return MISSING
	if int(wt.get("conflicts", 0)) > 0 or not String(wt.get("operation", "")).is_empty():
		return CONFLICT
	if int(wt.get("unsaved", 0)) > 0:
		return UNSAVED
	if bool(wt.get("locked", false)):
		return LOCKED
	if int(wt.get("changed", 0)) > 0:
		return CHANGES
	if is_finished(wt):
		return FINISHED
	return &""


## A repository's marker from its worktrees: a conflict or operation in any
## of them, else unsaved edits, else changed files in any.
static func of_worktrees(worktrees: Array[Dictionary]) -> StringName:
	var out: StringName = &""
	for wt: Dictionary in worktrees:
		if int(wt.get("conflicts", 0)) > 0 or not String(wt.get("operation", "")).is_empty():
			return CONFLICT
		if int(wt.get("unsaved", 0)) > 0:
			out = UNSAVED
		elif int(wt.get("changed", 0)) > 0 and out == &"":
			out = CHANGES
	return out


## A repository's marker from Home's summary of it.
static func of_summary(conflicts: bool, changes: int) -> StringName:
	return CONFLICT if conflicts else (CHANGES if changes > 0 else &"")


## Whether `marker` is a dot, which keeps its own small size.
static func is_dot(marker: StringName) -> bool:
	return marker in [UNSAVED, CHANGES]


## The card line of a worktree with unsaved edits: "2 unsaved", or "".
static func unsaved_text(wt: Dictionary) -> String:
	var files: int = int(wt.get("unsaved", 0))
	return TranslationServer.translate("%d unsaved") % files if files > 0 else ""


## Whether the row's work is finished: its branch merged, squashed into the
## base or gone on the remote.
static func is_finished(wt: Dictionary) -> bool:
	return not String(wt.get("finished", "")).is_empty()


## The card line of a finished worktree: "Merged into main", or "" when live.
static func finished_text(wt: Dictionary) -> String:
	var into: String = String(wt.get("finished_into", ""))
	match String(wt.get("finished", "")):
		"merged":
			return TranslationServer.translate("Merged into %s") % into
		"squashed":
			return TranslationServer.translate("Squash-merged into %s") % into
		"gone":
			if into.is_empty():
				return String(TranslationServer.translate("Gone on the remote"))
			return TranslationServer.translate("Gone on %s") % into
	return ""


## The picture of `marker`, white where `color` tints it.
static func texture(marker: StringName, from: Control) -> Texture2D:
	if marker == &"":
		return null
	if is_dot(marker):
		var tint: StringName = &"unsaved_color" if marker == UNSAVED else &"changes_color"
		return AppTheme.dot(from.get_theme_color(tint, THEME_TYPE))
	if marker in [CONFLICT, FINISHED]:
		return AppTheme.tintable_icon(marker)
	return AppTheme.icon(marker)


## The modulate `marker`'s texture takes.
static func color(marker: StringName, from: Control) -> Color:
	match marker:
		CONFLICT:
			return from.get_theme_color(&"conflict_color", THEME_TYPE)
		FINISHED:
			return from.get_theme_color(&"finished_color", THEME_TYPE)
	return Color.WHITE


## Shows `marker` in `rect` (hidden when there is none), at the theme's
## `size`; the dot keeps its own small size.
static func show_in(rect: TextureRect, marker: StringName) -> void:
	rect.texture = texture(marker, rect)
	rect.modulate = color(marker, rect)
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	rect.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED if is_dot(marker) \
			else TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	var side: float = float(rect.get_theme_constant(&"size", THEME_TYPE))
	rect.custom_minimum_size = Vector2(side, side)
	rect.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	rect.visible = marker != &""


## A new TextureRect showing `marker`.
static func make(marker: StringName, parent: Control) -> TextureRect:
	var rect: TextureRect = TextureRect.new()
	rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	rect.set_meta(&"marker", String(marker))
	parent.add_child(rect)
	show_in(rect, marker)
	return rect
