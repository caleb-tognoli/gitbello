class_name LineHistoryList
extends FileHistoryList
## Line history's rows: the commits that changed some lines, drawn as a
## file's versions with the counts of those lines alone, after the
## uncommitted changes to them (`RepoSession.line_history_rows`).

## The view whose line history the rows are of.
var view_id: String = ""


## Shows the history (`RepoSession.line_history_info`) with the rows of
## `picked` selected, the first of them with the cursor (`picked_ids`), or
## the newest row without any still there. Emits nothing.
func show_rows(info: Dictionary, picked: PackedStringArray) -> void:
	_has_working = bool(info.get("has_working", false))
	_working = info.get("working", {})
	_count = int(info.get("count", 0))
	reload()
	var rows: PackedInt32Array = PackedInt32Array()
	for id: String in picked:
		var row: int = row_of(id)
		if row >= 0:
			rows.append(row)
	if rows.is_empty() and row_count() > 0:
		rows.append(0)
	set_block_signals(true)
	select_only(rows[0] if not rows.is_empty() else -1)
	set_block_signals(false)
	for row: int in rows:
		_selected[row] = true
	queue_redraw()


## The selected rows, newest first: a commit's hash, or `working`.
func picked_ids() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	var rows: PackedInt32Array = selected_rows()
	rows.sort()
	for row: int in rows:
		out.append("working" if is_working_row(row) else hash_at(row))
	return out


func _commit_index(oid: String) -> int:
	return session.line_history_index(view_id, oid)


func _fetch_commits(start: int, count: int) -> Array[Dictionary]:
	return session.line_history_rows(view_id, start, count)


func _working_tip() -> String:
	return tr("What you changed in these lines since the last commit")
