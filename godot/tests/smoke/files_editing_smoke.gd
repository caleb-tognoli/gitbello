extends SmokeTest
## Typing in the Files view (docs/FILES_VIEW.md, Typing): the caret from the
## tree, the first edit keeping the preview tab, the dots of the tab, the
## tree and the path, the save, Ctrl+Z past it and its undo, Replace all, two tabs with
## unsaved edits and the question before one, all or the view closes (Cancel,
## Discard, Save), a launch's request waiting for it, another version asking
## nothing, a file changed on disk, a conflicted file saved without markers,
## an empty file in Files and behind Changes' Edit, and a file that can't be
## typed in. Builds its own repository. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILES: WorktreeView.View = WorktreeView.View.FILES

var _main: Main = null
var _view: WorktreeView = null
var _files: FilesView = null
var _session: RepoSession = null
var _text: DiffView = null
var _repo: String = ""


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("files_editing_smoke: no --fixtures, skipped")
		return
	_repo = fixtures.path_join("files-editing")
	_build_repo()
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	_view = _main.open_repo(_repo).active_view()
	_files = _view.files_view()
	_session = _view.session
	_text = _files.panel().view()
	expect(await wait_until(func() -> bool: return _session.is_ready() and _session.change_count() == 2), "the repository loads")
	expect(Actions.run_action(&"view.files"), "Files opens")
	expect(await wait_until(func() -> bool: return _files.list().shown_row_of("a.txt") >= 0), "the tree lists the files")

	await _check_typing()
	await _check_replace()
	await _check_closing()
	await _check_versions()
	await _check_disk()
	await _check_conflict()
	await _check_empty()
	await _check_read_only()
	_main.queue_free()
	await get_tree().process_frame


## Right from the tree puts the caret in; a key keeps the tab and shows the
## dots; Ctrl+S saves, Ctrl+Z goes past the save and Edit → Undo takes it back.
func _check_typing() -> void:
	var list: FilesTreeList = _files.list()
	list.grab_focus()
	list.select_only(list.shown_row_of("a.txt"))
	expect(await _shows("a.txt"), "a.txt shows")
	press("Right")
	expect(await _caret(Vector2i(0, 0)), "Right puts a caret on its first line")
	press("End")
	expect(bool(_files.current_tab()["preview"]), "a caret alone keeps the preview tab")
	type_text("!")
	expect(await wait_until(func() -> bool: return _line(0) == "one!"), "the key is typed: %s" % _line(0))
	expect(await wait_until(func() -> bool: return not bool(_files.current_tab()["preview"])), "and the tab is kept")
	expect(await _dots(PackedStringArray(["a.txt"])), "the tab has the dot: %s" % [_files.tabs().unsaved_paths()])
	expect_eq(list.unsaved, PackedStringArray(["a.txt"]), "so has its row")
	expect(_files.panel().is_unsaved_shown(), "and the path")
	expect_eq(read_file(_repo.path_join("a.txt")), "one\ntwo\n", "nothing is written yet")
	press("Ctrl+S")
	expect(await _saved("a.txt", "one!\ntwo\n"), "Ctrl+S saves it")
	expect(await _dots(PackedStringArray()), "without a dot")
	press("Ctrl+Z")
	expect(await wait_until(func() -> bool: return _line(0) == "one"), "Ctrl+Z goes past the save: %s" % _line(0))
	expect(await _dots(PackedStringArray(["a.txt"])), "the file is unsaved again")
	expect(Actions.run_action(&"edit.undo"), "Edit → Undo runs")
	expect(await _saved("a.txt", "one\ntwo\n"), "and takes the save back on disk")
	expect(await _dots(PackedStringArray()), "nothing is unsaved")
	press("Escape")
	expect(not _text.is_editing(), "Escape leaves the text")
	press("Left")
	expect(list.has_focus(), "then Left goes to the tree")


func _check_replace() -> void:
	expect(Actions.run_action(&"diff.replace"), "Replace in file opens: %s" % Actions.disabled_reason(&"diff.replace"))
	_text.find.field().set_text("two")
	expect(await wait_until(func() -> bool: return _text.find.count_text() == "1/1"), "one match: %s" % _text.find.count_text())
	_text.find.replace_field().set_text("2")
	expect(Actions.run_action(&"diff.replace_all"), "Replace all runs")
	expect(await wait_until(func() -> bool: return _line(1) == "2"), "it is replaced: %s" % _line(1))
	expect(await _dots(PackedStringArray(["a.txt"])), "unsaved")
	_text.find.close()


## Two tabs with unsaved edits: the question about one, about all, about the
## view; Cancel closes nothing, and a launch's request waits meanwhile.
func _check_closing() -> void:
	await _type("b.txt", "B")
	expect(await _dots(PackedStringArray(["a.txt", "b.txt"])), "two unsaved tabs, no question between them")
	press("Ctrl+W")
	expect_eq(_question(), "Unsaved edits: b.txt", "Ctrl+W asks about its file")
	expect(_main.open_requests().is_blocked(), "a launch's request waits")
	_unsaved().answer("cancel")
	await get_tree().process_frame
	expect(not _main.open_requests().is_blocked(), "no longer")
	expect_eq(_files.tabs().shown_tabs().size(), 2, "Cancel closes nothing")
	expect(Actions.run_action(&"files.close"), "Close files runs")
	expect_eq(_question(), "Unsaved edits: a.txt|b.txt", "it asks once about both")
	_unsaved().answer("cancel")
	await get_tree().process_frame
	expect(_view.view == FILES and _files.tabs().shown_tabs().size() == 2, "Cancel leaves the view")
	expect(Actions.run_action(&"files.close_others"), "Close others runs")
	expect_eq(_question(), "Unsaved edits: a.txt", "it asks about the others only")
	_unsaved().answer("discard")
	expect(await wait_until(func() -> bool: return _files.tabs().shown_tabs().size() == 1), "Discard closes the other tab")
	expect_eq(read_file(_repo.path_join("a.txt")), "one\ntwo\n", "its typing is gone")
	expect_eq(_unsaved().paths(), PackedStringArray(["b.txt"]), "in every view")
	expect(Actions.run_action(&"files.close_tab"), "Close runs")
	_unsaved().answer("ok")
	expect(_main.open_requests().is_blocked(), "a launch's request waits for the save too")
	expect(await _saved("b.txt", "Bb\n"), "Save writes it")
	expect(await wait_until(func() -> bool: return _files.tabs().shown_tabs().is_empty()), "and closes the tab")


## Another version shows no dot and closes without a question; the text waits.
func _check_versions() -> void:
	await _type("a.txt", "A")
	_files.set_version("refs/heads/topic")
	expect(await wait_until(func() -> bool: return _files.version() == "refs/heads/topic" and _line(0) == "one"), "topic's text")
	expect(await _dots(PackedStringArray()), "has no dot")
	_text.grab_focus()
	expect(not _files.typed_path().contains("a"), "nor typing")
	_files.set_version("")
	expect(await wait_until(func() -> bool: return _files.is_working() and _line(0) == "Aone" and _text.is_editing()),
			"back, the caret is in the text again")
	_files.set_version("refs/heads/topic")
	expect(await wait_until(func() -> bool: return _files.version() == "refs/heads/topic" and _line(0) == "one"), "topic again")
	expect(not _text.is_editing() and await _dots(PackedStringArray()), "without a caret")
	expect(Actions.run_action(&"files.close_tab"), "Close runs")
	expect(_unsaved().open_dialog() == null, "without a question")
	_files.set_version("")
	expect(await wait_until(func() -> bool: return _files.is_working()), "back on the working copy")
	_files.open_file("a.txt", false)
	expect(await _shows("a.txt") and await wait_until(func() -> bool: return _line(0) == "Aone"), "the typing is there")


## Changed on disk under the typing: the strip and its Reload.
func _check_disk() -> void:
	write_file(_repo.path_join("a.txt"), "disk\n")
	_session.refresh()
	expect(await wait_until(func() -> bool: return not _files.panel().disk_bar_text().is_empty()), "the strip shows")
	expect_eq(_line(0), "Aone", "over the typing")
	_files.panel().disk_action.emit("reload")
	expect(await wait_until(func() -> bool: return _line(0) == "disk"), "Reload shows the file")
	expect(await wait_until(func() -> bool: return _files.panel().disk_bar_text().is_empty()), "without the strip")


## A conflicted file is text here, markers included; saved without them it
## is resolved.
func _check_conflict() -> void:
	_files.open_file("c.txt", false)
	expect(await _shows("c.txt") and _line(0).begins_with("<<<<<<<"), "the markers show: %s" % _line(0))
	_text.grab_focus()
	await _begin()
	press("Ctrl+A")
	type_text("mine")
	expect(await _dots(PackedStringArray(["c.txt"])), "typed over")
	press("Ctrl+S")
	expect(await _saved("c.txt", "mine\n") or read_file(_repo.path_join("c.txt")) == "mine", "saved")
	expect(await wait_until(func() -> bool:
		return not _git(["ls-files", "-u"]).contains("c.txt")), "with no marker left it is staged")


## An empty file's line 1, in Files and behind Edit in Changes.
func _check_empty() -> void:
	_files.open_file("empty.txt", false)
	expect(await _shows("empty.txt") and _text.row_count() == 1, "an empty file has a line to type on")
	_text.grab_focus()
	await _begin()
	type_text("x")
	expect(await wait_until(func() -> bool: return _line(0) == "x"), "it takes a key: %s" % _line(0))
	_unsaved().session.discard_drafts(PackedStringArray(["empty.txt"]))
	_view.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = _view.changes()
	var panel: DiffPanel = changes.diff_panel()
	expect(await wait_until(func() -> bool: return _session.change_index("new.txt") >= 0), "new.txt is listed")
	changes.list().select_only(_session.change_index("new.txt"))
	expect(await wait_until(func() -> bool:
		return panel.message_text() == "New empty file" and panel.card_buttons().has("Edit")),
			"a new empty file's card has Edit: %s %s" % [panel.message_text(), panel.card_buttons()])
	panel.card_action.emit("edit_empty")
	expect(await wait_until(func() -> bool: return changes.diff_view().row_count() == 1 and changes.diff_view().is_editing()),
			"which opens its line 1")
	type_text("n")
	expect(await wait_until(func() -> bool: return _unsaved().is_unsaved("new.txt")), "to type on")
	_session.discard_drafts(PackedStringArray(["new.txt"]))
	_view.show_view(FILES)


func _check_read_only() -> void:
	_files.open_file("utf16.txt", false)
	expect(await _shows("utf16.txt"), "a UTF-16 file shows")
	expect_eq(_files.panel().read_only_reason(), tr("Read-only: UTF-16"), "the lock says why")
	_text.grab_focus()
	_text.select_only(0)
	type_text("x")
	expect(not _text.is_editing() and _unsaved().paths().is_empty(), "and nothing is typed")


# --- Helpers -----------------------------------------------------------------------

func _unsaved() -> UnsavedEdits:
	return _view.changes().unsaved()


## The open question's title and files.
func _question() -> String:
	var dialog: FormDialog = _unsaved().open_dialog()
	if dialog == null:
		return ""
	var files: PackedStringArray = PackedStringArray()
	var shown: String = "%s %s" % [dialog.question_text(), dialog.item_texts()]
	for file: String in _unsaved().paths():
		if shown.contains(file):
			files.append(file)
	return "%s: %s" % [dialog.title, "|".join(files)]


## Opens `path` and types `text` at its start.
func _type(path: String, text: String) -> void:
	_files.open_file(path, false)
	expect(await _shows(path), "%s shows" % path)
	_text.grab_focus()
	await _begin()
	type_text(text)
	expect(await wait_until(func() -> bool: return _unsaved().is_unsaved(path)), "%s is typed in" % path)


## Puts a typing caret at the start of the file shown.
func _begin() -> void:
	_text.editor.claim(func() -> void: _text.editor.place(Vector2i(0, 0)))
	expect(await _caret(Vector2i(0, 0)), "the caret shows")


func _caret(at: Vector2i) -> bool:
	return await wait_until(func() -> bool: return _text.is_editing() and _text.editor.caret() == at)


func _line(row: int) -> String:
	return _text.line_text(row) if row < _text.row_count() else ""


func _dots(paths: PackedStringArray) -> bool:
	return await wait_until(func() -> bool: return _files.tabs().unsaved_paths() == paths)


func _saved(path: String, text: String) -> bool:
	return await wait_until(func() -> bool: return read_file(_repo.path_join(path)) == text)


## Waits until the file at `path` is read and shown.
func _shows(path: String) -> bool:
	return await wait_until(func() -> bool:
		return _files.current_path() == path and not String(_files.info()["kind"]).is_empty() \
				and _files.panel().shown_path() == path)


func _build_repo() -> void:
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(["init", "-q", "-b", "main"])
	_git(["config", "user.name", "Smoke"])
	_git(["config", "user.email", "s@example.com"])
	_git(["config", "core.autocrlf", "false"])
	write_file(_repo.path_join("a.txt"), "one\ntwo\n")
	write_file(_repo.path_join("b.txt"), "b\n")
	write_file(_repo.path_join("c.txt"), "base\n")
	write_file(_repo.path_join("empty.txt"), "")
	write_bytes(_repo.path_join("utf16.txt"), PackedByteArray([0xFF, 0xFE, 0x61, 0, 0x0A, 0]))
	_git(["add", "-A"])
	_git(["commit", "-q", "-m", "Files"])
	_git(["checkout", "-q", "-b", "topic"])
	write_file(_repo.path_join("c.txt"), "theirs\n")
	_git(["commit", "-qam", "Theirs"])
	_git(["checkout", "-q", "main"])
	write_file(_repo.path_join("c.txt"), "ours\n")
	_git(["commit", "-qam", "Ours"])
	_git(["merge", "-q", "topic"], false)
	write_file(_repo.path_join("new.txt"), "")


func _git(args: Array, works: bool = true) -> String:
	var output: Array = []
	var all: PackedStringArray = PackedStringArray(["-C", _repo])
	all.append_array(PackedStringArray(args))
	var code: int = OS.execute("git", all, output, true)
	expect((code == 0) == works, "git %s: %s" % [" ".join(PackedStringArray(args)), output])
	return String(output[0]) if not output.is_empty() else ""
