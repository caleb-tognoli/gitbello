class_name ViewOptions
extends RefCounted
## The View section of a file list's options popover (docs/UX.md, "File
## lists as a tree"): Show, List or Tree, and for a list with All files
## mode, Diff, One file or All files. A choice runs the list's action, so
## the palette, the menus and the popover stay one path; the popover reads
## the actions' checked state each time it opens. Neither is counted: view
## settings put no badge on the options button.

## Adds the View section to `popover`: Show runs `tree_action`, Diff (with
## `all_files_action`) runs that one.
static func add(popover: OptionsPopover, tree_action: StringName, all_files_action: StringName = &"") -> void:
	popover.add_section("View", &"", &"FileTree")
	popover.add_segmented("show", "Show", [
		{"id": "list", "icon": "FileList", "label": "List", "tooltip": "Show the files as a list", "action": tree_action},
		{"id": "tree", "icon": "FileTree", "label": "Tree", "tooltip": "Show the files as a tree", "action": tree_action},
	], "list")
	if all_files_action != &"":
		popover.add_segmented("diff", "Diff", [
			{"id": "one", "icon": "TextFile", "label": "One file", "tooltip": "The selected file's diff",
				"action": all_files_action},
			{"id": "all", "icon": "AllFiles", "label": "All files", "tooltip": "Every file in one scroll",
				"action": all_files_action},
		], "one")
	popover.about_to_popup.connect(func() -> void: sync(popover, tree_action, all_files_action))
	popover.changed.connect(func(id: String, value: Variant) -> void:
		var action: StringName = tree_action if id == "show" else all_files_action if id == "diff" else &""
		if action == &"":
			return
		var on: bool = String(value) == ("tree" if id == "show" else "all")
		if on != Actions.get_action(action).is_checked():
			Actions.run_action(action)
		sync(popover, tree_action, all_files_action))


## Shows the actions' state in `popover`.
static func sync(popover: OptionsPopover, tree_action: StringName, all_files_action: StringName = &"") -> void:
	var tree: ActionRegistry.Action = Actions.get_action(tree_action)
	popover.set_value("show", "tree" if tree != null and tree.is_checked() else "list")
	if all_files_action != &"":
		var all_files: ActionRegistry.Action = Actions.get_action(all_files_action)
		popover.set_value("diff", "all" if all_files != null and all_files.is_checked() else "one")
