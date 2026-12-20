class_name ClosedTabs
extends RefCounted
## The tabs Reopen closed tab brings back (UX.md Repo tabs), for this run only.
## Each entry is what one close removed: one tab, or every tab a Close
## others, Close tabs to the right or Close all tabs closed. A tab is a
## record: `{"path": String}` (a repository, by the selected worktree's
## path) or `{"page": StringName}` (an app page), with `"index"` (its place
## when it closed) and `"current"` (whether it was the shown tab).

## How many entries are kept; older ones are dropped.
const KEEP: int = 20

var _entries: Array[Array] = []


## Starts an entry the closes of one action add to (`add`). Empty entries
## left by a close that was cancelled before its first tab are dropped.
func begin() -> Array:
	_entries = _entries.filter(func(kept: Array) -> bool: return not kept.is_empty())
	var entry: Array = []
	_entries.append(entry)
	while _entries.size() > KEEP:
		_entries.pop_front()
	return entry


## Adds `record` to `entry` (from `begin`); an empty record is left out.
static func add(entry: Array, record: Dictionary) -> void:
	if not record.is_empty():
		entry.append(record)


## Takes the newest entry with a record `is_closed` (`func(record) -> bool`)
## still says is closed, dropping the entries before it whose tabs are all
## open again; returns its closed records, newest first, or [] when none is
## left.
func take(is_closed: Callable) -> Array[Dictionary]:
	while not _entries.is_empty():
		var entry: Array = _entries.pop_back()
		var out: Array[Dictionary] = []
		for i: int in range(entry.size() - 1, -1, -1):
			var record: Dictionary = entry[i]
			if is_closed.call(record):
				out.append(record)
		if not out.is_empty():
			return out
	return []


## Whether an entry still has a record `is_closed` says is closed.
func has_closed(is_closed: Callable) -> bool:
	for entry: Array in _entries:
		for record: Variant in entry:
			if is_closed.call(record as Dictionary):
				return true
	return false


func clear() -> void:
	_entries.clear()
