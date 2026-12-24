extends SmokeTest
## The Files view's calls on `RepoSession` (docs/FILES_VIEW.md), without a
## view: the tree's rows, a folder opened, the filter, files opened in tabs
## as diff slot `files` with Find, a version that is there and one that is
## not, the state saved and restored, and the Show ignored files setting. On
## fixture `history` (read-only). Skipped without `--fixtures`.

const FILE: String = "src/login/auth.rs"

var _seen: Dictionary[String, int] = {}
var _failed: String = ""


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("files_view_smoke: no --fixtures, skipped")
		return
	var session: RepoSession = Core.open_session(fixtures.path_join("history"))
	add_child(session)
	session.files_tree_changed.connect(_count.bind("tree"))
	session.files_view_changed.connect(_count.bind("view"))
	session.files_file_changed.connect(_count.bind("file"))
	session.files_version_failed.connect(func(spec: String, _error: Dictionary) -> void: _failed = spec)
	expect_eq(session.files_tree_info()["rows"], 0, "no rows before the view shows")
	expect_eq(session.files_state(), "", "nothing to save either")

	session.files_set_visible(true)
	expect(await wait_until(func() -> bool: return session.files_tree_row_of("notes.txt") >= 0), "the files list")
	expect(_seen.get("tree", 0) > 0, "files_tree_changed comes")
	expect_eq(session.files_info()["working"], true, "of the working copy")
	expect(session.files_shows(""), "files_shows says so")
	var notes: Dictionary = _row(session, "notes.txt")
	expect_eq([notes["kind"], notes["code"], notes["depth"]], ["file", "?", 0], "an untracked file's row")
	var folder: Dictionary = session.files_tree_rows(0, 1)[0]
	expect_eq([folder["kind"], folder["open"], folder["changed"]], ["folder", false, 1], "a closed folder's row")

	session.files_tree_reveal(FILE)
	var row: int = session.files_tree_row_of(FILE)
	expect(row > 0, "reveal opens the folders of a file")
	expect_eq(session.files_tree_rows(row, 1)[0]["code"], "M", "the edited file's status")
	expect_eq(session.files_tree_parent(row), 0, "its folder's row")
	session.files_tree_collapse_all()
	expect_eq(session.files_tree_row_of(FILE), -1, "folders close")
	session.files_set_filter("AUTH")
	expect_eq(session.files_tree_info()["matches"], 1, "the filter finds it")
	session.files_set_filter("")
	session.files_tree_set_open(folder["path"], true)

	# Open files, shown through the diff slots' calls.
	session.files_open(FILE, false)
	expect(await _reads(session, "text"), "the file opens")
	expect(_seen.get("file", 0) > 0 and _seen.get("view", 0) > 0, "its signals come")
	var info: Dictionary = session.slot_diff_info("files")
	expect_eq([info["state"], info["kind"], info["content"], info["viewer"]], ["ready", "file", "text", "text"],
		"as slot files")
	expect(not (info["can_expand"] as bool), "nothing of it is folded away")
	expect(not info.has("pickable"), "its lines take no ticks")
	var lines: Array[Dictionary] = session.slot_diff_lines("files", 0, 1)
	expect_eq([lines[0]["text"], lines[0]["new"]], ["use std::time::Duration;", 1], "its first line")
	expect_eq(session.set_find("files", "duration", {}), "", "Find takes the slot")
	expect(session.find_info("files", false)["count"] as int > 0, "and finds in it")
	session.set_find("files", "", {})
	expect(not session.draft_begin("files"), "typing in it is refused")
	expect_eq(_row(session, FILE)["current"], true, "the tree marks the open file")
	session.files_open("notes.txt", true)
	expect(await _reads(session, "text"), "a second file opens")
	var tabs: Array[Dictionary] = session.files_tabs()
	expect_eq([tabs[0]["preview"], tabs[1]["preview"], tabs[1]["current"]], [true, false, true], "a preview and a kept tab")
	session.files_set_tab_view(tabs[1]["id"], "line 2")
	session.files_move_tab(tabs[1]["id"], 0)
	session.files_keep_tab(tabs[0]["id"])
	session.files_step_tab(true)
	expect_eq(session.files_info()["path"], FILE, "tabs move and step")

	# Another version, one that isn't there, and back.
	session.files_open_at("topic", FILE, false)
	expect(await wait_until(func() -> bool: return session.files_shows("refs/heads/topic")), "a branch shows")
	expect_eq(session.files_info()["name"], "topic", "by its name")
	session.files_select_tab(tabs[1]["id"])
	expect(await _reads(session, "missing"), "a file not in it says so")
	session.files_set_version("nowhere")
	expect(await wait_until(func() -> bool: return _failed == "nowhere"), "a version not there is reported")
	expect(session.files_shows("topic"), "and changes nothing")

	var state: String = session.files_state()
	session.files_close()
	expect(session.files_tabs().is_empty(), "closing forgets the tabs")
	session.files_restore(state)
	session.files_set_visible(true)
	expect(await _reads(session, "missing"), "the saved state comes back")
	expect_eq(session.files_tabs()[0]["view"], "line 2", "with each tab's view")
	expect_eq(session.files_state(), state, "as it was saved")
	session.files_close_tab(session.files_info()["tab"])
	expect_eq(session.files_tabs().size(), 1, "a tab closes")

	expect(Core.files_show_ignored(), "ignored files show by default")
	expect(Core.set_files_show_ignored(false), "the setting saves")
	expect(not Core.files_show_ignored(), "and holds")
	Core.close_session(session)
	session.queue_free()


func _count(what: String) -> void:
	_seen[what] = _seen.get(what, 0) + 1


func _row(session: RepoSession, path: String) -> Dictionary:
	return session.files_tree_rows(session.files_tree_row_of(path), 1)[0]


## Waits until the current tab's file was read as `kind`.
func _reads(session: RepoSession, kind: String) -> bool:
	return await wait_until(func() -> bool: return session.files_info()["kind"] == kind)
