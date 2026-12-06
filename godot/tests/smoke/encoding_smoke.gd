extends SmokeTest
## Encodings in diffs. A file whose only change is a UTF-8 byte order mark
## shows a card with Restore BOM and Show diff, whose diff starts with a
## "Byte order mark added" row; a BOM removed beside other edits keeps the
## diff with the row above it; a UTF-16 file diffs as text without line
## checkboxes or a caret, its header path saying to tick the whole file; a
## file saved as UTF-16 gets an "Encoding: UTF-8 → UTF-16 LE" row; a commit
## that only changed a file's encoding shows the card in History. Restore
## BOM (card, action) puts the mark back and Undo brings the edit back. Uses
## the `encoding` fixture (it restores a file and undoes it). Skipped
## without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("encoding_smoke: no --fixtures, skipped")
		return
	Core.set_diff_mode("text", "unified")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(fixtures.path_join("encoding"))
	var session: RepoSession = page.session
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	var panel: DiffPanel = changes.diff_panel()
	var view: DiffView = panel.view()
	expect(await wait_until(func() -> bool: return session.change_count() == 4), "four changed files")

	# Only a BOM added: the card, then its diff with the row first.
	expect(await _select(changes, session, "Program.cs"), "Program.cs's diff loads")
	expect_eq(String(session.diff_info().get("bom", "")), "added", "diff_info has the BOM")
	expect_eq(panel.message_text(), "Byte order mark added", "the card says it")
	expect_eq(panel.card_buttons(), PackedStringArray(["Restore BOM", "Show diff"]),
			"with Restore BOM and Show diff")
	expect_eq(view.row_count(), 0, "no diff behind the card")
	expect(Actions.is_enabled(&"changes.restore_bom"), "Restore BOM applies")
	panel.card_action.emit("eol_show_diff")
	expect(view.row_count() > 0 and panel.message_text().is_empty(), "Show diff shows the diff")
	expect_eq(_marker_rows(view, "bom"), [0] as Array[int], "its row comes first")
	if view.row_count() > 0:
		expect_eq(DiffView.marker_label(view.row_data(0)), "Byte order mark added", "and says what changed")
	expect(view.pickable, "a UTF-8 file keeps its checkboxes")
	panel.choose_mode("split")
	await get_tree().process_frame
	if view.row_count() > 0:
		var row: Dictionary = view.row_data(0)
		expect(row["left"] == row["right"] and String((row["left"] as Dictionary).get("marker", "")) == "bom",
				"side by side, the row spans both sides")
	panel.choose_mode("unified")
	await get_tree().process_frame

	# A BOM removed beside an edit: the diff with the row above it.
	expect(await _select(changes, session, "notes.md"), "notes.md's diff loads")
	expect(panel.message_text().is_empty() and view.row_count() > 0, "no card: the text changed too")
	expect_eq(_marker_rows(view, "bom"), [0] as Array[int], "the row comes first")
	if view.row_count() > 0:
		expect_eq(DiffView.marker_label(view.row_data(0)), "Byte order mark removed", "removed")

	# A UTF-16 file: read-only text.
	expect(await _select(changes, session, "app.rc"), "app.rc's diff loads")
	var info: Dictionary = session.diff_info()
	expect_eq(String(info.get("decoded", "")), "UTF-16 LE", "decoded from UTF-16 LE")
	expect_eq(String(info.get("content", "")), "text", "as text")
	expect(_text_rows(view).has("CAPTION \"Über gitbello ✓\""), "with the new caption: %s" % [_text_rows(view)])
	expect(_marker_rows(view, "encoding").is_empty(), "no row: the encoding stayed the same")
	expect(not view.pickable, "no checkboxes")
	expect(not bool(info.get("pickable", true)), "lines cannot be picked")
	expect(panel.path_tooltip().contains("UTF-16 LE: tick the whole file in the list"),
			"the path says why: %s" % panel.path_tooltip())
	expect(not Actions.is_enabled(&"changes.restore_bom"), "no BOM to restore")

	# Saved as UTF-16 with a line changed: the encoding row.
	expect(await _select(changes, session, "setup.ps1"), "setup.ps1's diff loads")
	expect_eq(_marker_rows(view, "encoding"), [0] as Array[int], "the encoding row comes first")
	if view.row_count() > 0:
		expect_eq(DiffView.marker_label(view.row_data(0)), "Encoding: UTF-8 → UTF-16 LE", "it says what changed")

	# Restore BOM from the card, then Undo.
	expect(await _select(changes, session, "Program.cs"), "Program.cs again")
	expect(view.row_count() > 0, "Show diff holds for the file")
	changes.restore_bom()
	expect(await wait_until(func() -> bool: return session.change_count() == 3), "Program.cs has no changes left")
	expect(changes.can_undo_discard(), "it can be undone")
	expect_eq(Actions.get_action(&"changes.undo_discard").menu_label, "Undo discard",
			"a restore's undo is not named after a patch")
	changes.undo_discard()
	expect(await wait_until(func() -> bool: return session.change_count() == 4), "Undo brings the BOM back")

	# History: the commit that saved the registry file as UTF-16.
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	var commits: CommitList = page.history().commit_list()
	expect(await wait_until(func() -> bool: return commits.row_count() == 2), "two commits")
	commits.select_only(0)
	expect(await wait_until(func() -> bool:
		var commit_info: Dictionary = session.commit_diff_info()
		return String(commit_info.get("state", "")) == "ready" and String(commit_info.get("path", "")) == "strings.reg"),
			"the commit's diff loads")
	expect_eq(details.diff_panel().message_text(), "Encoding: UTF-8 → UTF-16 LE", "History shows the card")
	expect_eq(details.diff_panel().card_buttons(), PackedStringArray(), "nothing to show or restore")

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## The text of `view`'s unified rows, without leading spaces.
func _text_rows(view: DiffView) -> PackedStringArray:
	var texts: PackedStringArray = PackedStringArray()
	for row: int in view.row_count():
		texts.append(String(view.row_data(row).get("text", "")).strip_edges())
	return texts


## Rows of `view` holding a `marker` row (either side).
func _marker_rows(view: DiffView, marker: String) -> Array[int]:
	var rows: Array[int] = []
	for row: int in view.row_count():
		var data: Dictionary = view.row_data(row)
		var lines: Array = [data] if not view.side_by_side else [data.get("left", {}), data.get("right", {})]
		for line: Dictionary in lines:
			if int(line.get("kind", -1)) == DiffView.KIND_MARKER and String(line.get("marker", "")) == marker:
				rows.append(row)
				break
	return rows


## Highlights `path` in Changes and waits for its diff.
func _select(changes: ChangesView, session: RepoSession, path: String) -> bool:
	var index: int = -1
	for row: int in changes.list().row_count():
		if changes.list().path_at(row) == path:
			index = row
	if index < 0:
		return false
	changes.list().select_only(index)
	return await wait_until(func() -> bool:
		var info: Dictionary = session.diff_info()
		return String(info.get("path", "")) == path and String(info.get("state", "")) == "ready")
