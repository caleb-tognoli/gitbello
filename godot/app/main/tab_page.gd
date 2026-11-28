class_name TabPage
extends RefCounted
## One of the app's own pages a tab can hold besides repositories (UX.md Repo
## tabs): Home, Activity. Each kind is open at most once, can sit anywhere in
## the tab bar and is saved with the tabs by `kind`. Main registers each kind
## with `Main.add_page_kind`.

## Saved with the tabs (`Core.save_tabs`'s `page`).
var kind: StringName = &""
## The tab's title, a translation key.
var title: String = ""
## The tab's icon (`AppTheme.icon`).
var icon: StringName = &""
## The page itself, a child of the shell's content area.
var node: Control = null
## Shown in place of the tab bar when no tab is open, and goes back to that
## when its tab is the only one left (Home).
var fills_window: bool = false
## Called each time its tab is shown.
var shown: Callable = Callable()
## Has a tile in Home's Views section, which opens it.
var tile: bool = false


func _init(p_kind: StringName, p_title: String, p_icon: StringName, p_node: Control) -> void:
	kind = p_kind
	title = p_title
	icon = p_icon
	node = p_node
