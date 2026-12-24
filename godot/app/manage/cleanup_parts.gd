class_name CleanupParts
extends RefCounted
## What is selected in Clean up: rows as `RepoSession.cleanup_rows` gives
## them, whose parts (`branch`, `folder`, `remote`, each of `shelves`) are on
## or off. Two parts depend on each other: git deletes no branch that is
## checked out, so turning a folder off turns its branch off, and turning
## the branch on turns the folder on.


## The row's parts in the order shown: `[{kind, part}]` (`part` is the row's
## own dictionary).
static func of(row: Dictionary) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	for kind: String in ["branch", "folder", "remote"]:
		if row.has(kind):
			out.append({"kind": kind, "part": row[kind]})
	for shelf: Dictionary in row["shelves"]:
		out.append({"kind": "shelf", "part": shelf})
	return out


## `all`, `partial` or `none` of the parts of `rows` are on.
static func state(rows: Array[Dictionary]) -> String:
	var on: int = 0
	var count: int = 0
	for row: Dictionary in rows:
		for entry: Dictionary in of(row):
			count += 1
			on += 1 if bool(entry["part"]["on"]) else 0
	if on == 0:
		return "none"
	return "all" if on == count else "partial"


## Turns every part of `row` on or off.
static func set_all(row: Dictionary, on: bool) -> void:
	for entry: Dictionary in of(row):
		entry["part"]["on"] = on


## Turns part `index` of `row` (as `of` lists them) the other way, and with
## it the branch or folder that has to follow.
static func toggle(row: Dictionary, index: int) -> void:
	var entry: Dictionary = of(row)[index]
	var on: bool = not bool(entry["part"]["on"])
	entry["part"]["on"] = on
	var kind: String = String(entry["kind"])
	if kind == "folder" and not on and row.has("branch"):
		row["branch"]["on"] = false
	elif kind == "branch" and on and row.has("folder"):
		row["folder"]["on"] = true


## Whether a name in `row` contains `query` (lower case; "" matches all).
static func matches(row: Dictionary, query: String) -> bool:
	if query.is_empty():
		return true
	for entry: Dictionary in of(row):
		if name_of(entry).to_lower().contains(query):
			return true
	return false


## The name a part shows: a folder's last component, else its name.
static func name_of(entry: Dictionary) -> String:
	var part: Dictionary = entry["part"]
	if String(entry["kind"]) == "folder":
		return String(part["path"]).replace("\\", "/").trim_suffix("/").get_file()
	return String(part["name"])


## What to delete of `rows`, as `RepoSession.clean_up` takes it: `{folders,
## branches, remotes, shelves}`, with `rows` (how many have a part on) and
## `changed`, the folders with local changes.
static func picked(rows: Array[Dictionary]) -> Dictionary:
	var folders: PackedStringArray = PackedStringArray()
	var branches: PackedStringArray = PackedStringArray()
	var remotes: PackedStringArray = PackedStringArray()
	var shelves: PackedStringArray = PackedStringArray()
	var changed: Array[Dictionary] = []
	var count: int = 0
	for row: Dictionary in rows:
		var any: bool = false
		for entry: Dictionary in of(row):
			var part: Dictionary = entry["part"]
			if not bool(part["on"]):
				continue
			any = true
			match String(entry["kind"]):
				"folder":
					folders.append(String(part["path"]))
					if int(part["changed"]) > 0:
						changed.append(part)
				"branch":
					branches.append(String(part["name"]))
				"remote":
					remotes.append(String(part["name"]))
				"shelf":
					shelves.append(String(part["oid"]))
		count += 1 if any else 0
	return {"folders": folders, "branches": branches, "remotes": remotes, "shelves": shelves,
		"rows": count, "changed": changed}
