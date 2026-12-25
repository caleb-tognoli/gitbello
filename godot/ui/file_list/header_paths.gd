class_name HeaderPaths
extends Node
## What the path over a diff does beside a list of changed files: Changes', a
## commit's, Compare's and a shelf's, for the one-file diff (`add_panel`) and
## the cards of All files mode (`add_stream`) alike. A click on a folder opens
## its changed files under it (`FolderPopover`), one on the file name opens
## the file in Files; a right click opens the menu the list's row has, a
## folder's or the file's (docs/DIFF_VIEW.md, "The path").

## `func() -> FoldingFileList`: the list whose files the headers show.
var list: Callable = Callable()
## `func(path: String) -> void`: selects a card's file in the list, which
## scrolls nothing.
var select_card: Callable = Callable()
## `func(at: Vector2) -> void`: opens the menu of the list's selected file.
var open_file_menu: Callable = Callable()
## `func(folder: String, at: Vector2) -> void`: opens the menu of the folder
## `src/app/`, which may have no row in the list.
var open_folder_menu: Callable = Callable()

var _popover: FolderPopover = null


func add_panel(panel: DiffPanel) -> void:
	panel.path_links = true
	panel.path_clicked.connect(func(path: String, label: Control, rect: Rect2) -> void:
		if path.ends_with("/"):
			open_folder(path, label, rect)
		else:
			Actions.run_by_pointer(&"files.open", label))
	panel.folder_menu_requested.connect(func(folder: String, at: Vector2) -> void: open_folder_menu.call(folder, at))
	panel.header_menu_requested.connect(func(at: Vector2) -> void:
		var files: FoldingFileList = _files()
		var row: int = files.shown_row_of(panel.shown_path())
		# The file alone, also when others are highlighted with it.
		if row >= 0 and (files.cursor != row or files.selected_rows().size() > 1):
			files.select_only(row)
		files.grab_focus()
		open_file_menu.call(at))


func add_stream(stream: DiffStream) -> void:
	stream.path_clicked.connect(func(panel: DiffPanel, path: String, label: Control, rect: Rect2) -> void:
		if path.ends_with("/"):
			open_folder(path, label, rect)
			return
		# The caret's line counts in the card that has it; another card's
		# must not stand for this one.
		if stream.focused_panel() != panel:
			select_card.call(path)
			_files().grab_focus()
		Actions.run_by_pointer(&"files.open", label))
	stream.folder_menu_requested.connect(func(_panel: DiffPanel, folder: String, at: Vector2) -> void:
		open_folder_menu.call(folder, at))


## Lists `folder`'s changed files under `rect` of `label`.
func open_folder(folder: String, label: Control, rect: Rect2) -> void:
	if _popover == null:
		_popover = FolderPopover.new()
		add_child(_popover)
		_popover.file_chosen.connect(func(path: String) -> void:
			if DiffView.jump_runner.is_valid():
				DiffView.jump_runner.call(_reveal.bind(path))
			else:
				_reveal(path))
		_popover.menu_requested.connect(func(path: String, at: Vector2) -> void:
			# Unsaved typing may keep the diff where it is: then no menu.
			if _reveal(path):
				_open_file_menu.call_deferred(at))
	_popover.open_below(label, rect, _files(), folder)


func _open_file_menu(at: Vector2) -> void:
	open_file_menu.call(at)


## The popover, or null before it first opened (for tests and screenshots).
func popover() -> FolderPopover:
	return _popover


## Selects the file at `path` in the list, opening what hides its row.
## Whether it is selected now.
func _reveal(path: String) -> bool:
	var files: FoldingFileList = _files()
	if files == null or files.session == null:
		return false
	if files.reveal_file(path, files.session.folded_group_of(files.tree_list(), path)):
		files.grab_focus()
	return files.path_at(files.cursor) == path


func _files() -> FoldingFileList:
	return list.call() as FoldingFileList
