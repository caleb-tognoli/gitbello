extends SmokeTest
## Apply patch (docs/APPLY_PATCH.md) on a repository built here in the
## fixtures folder: `main` is "Base" (a.txt, b.txt) and "Bee" (b.txt's
## first line changed). Patches made from "Base": `plain.diff` (a.txt
## edited, c.txt added), `series.mbox` (the same as two commits),
## `conflict.diff` (b.txt's first line, which "Bee" changed too) and
## `stop.mbox` (d.txt added, then b.txt's first line: `git am` stops on
## it). Picks them through `ApplyPatchFlow.picker`, checks the form's rows,
## notes and button, applies, and undoes each. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const A: String = "1\n2\n3\n4\n5\n"
const B: String = "b1\nb2\n"

var _repo: String = ""
var _session: RepoSession = null
var _flow: ApplyPatchFlow = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("apply_patch_smoke: no --fixtures, skipped")
		return
	_repo = fixtures.path_join("apply-patch")
	var patches: String = fixtures.path_join("apply-patches")
	_build_repo(_repo, patches)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(_repo)
	_session = page.session
	_flow = page.ops().apply_patch_flow()
	# Picking remembers the folder (shared with Save as patch): put it back.
	var saved_folder: String = Core.last_patch_folder()
	expect(await wait_until(func() -> bool: return _session.is_ready()), "the repository opened")
	expect(not Actions.get_action(&"repo.apply_patch").label.is_empty(), "Apply patch… is registered")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"repo.apply_patch")), "Apply patch… is available")
	var base: String = _git(["rev-parse", "HEAD"])

	# A plain diff: its files, applied to the working copy, then undone.
	expect(await _pick(patches.path_join("plain.diff")), "the plain diff's form opens")
	var form: FormDialog = _flow.form()
	expect_eq(form.item_texts(), PackedStringArray(["a.txt", "c.txt"]), "it lists the patch's files")
	expect_eq(form.get_ok_button().text, "Apply", "Apply")
	expect_eq(_flow.file_facts("a.txt"), PackedStringArray(["+1 −1"]), "a.txt's lines")
	expect_eq(_flow.file_facts("c.txt"), PackedStringArray(["+1 −0"]), "c.txt's lines")
	var tints: Array[Color] = [form.get_theme_color(FileRowPainter.CODE_COLORS["M"], FileRowPainter.THEME_TYPE),
			form.get_theme_color(FileRowPainter.CODE_COLORS["A"], FileRowPainter.THEME_TYPE)]
	expect_eq(form.item_icon_colors(), tints, "the status icons take the file lists' colours")
	expect(tints[0] != Color.WHITE and tints[0] != tints[1], "modified and added differ: %s" % [tints])
	expect(form.field("how") == null, "a plain diff has no As commits")
	expect(form.submit(), "Apply runs")
	expect(await wait_until(func() -> bool: return read_file(_repo.path_join("c.txt")) == "c\n"), "c.txt is added")
	expect(read_file(_repo.path_join("a.txt")).contains("two"), "a.txt is edited")
	expect_eq(_git(["rev-parse", "HEAD"]), base, "nothing is committed")
	expect(await wait_until(func() -> bool: return Actions.get_action(&"edit.undo").menu_label == "Undo apply patch"),
			"Edit → Undo names the patch: %s" % Actions.get_action(&"edit.undo").menu_label)
	var palette: CommandPalette = main.palette()
	palette.open()
	palette.set_query("changes: undo")
	expect(palette.visible_labels().has("Changes: Undo apply patch"),
			"the palette names the patch too: %s" % palette.visible_labels())
	expect_eq(Actions.get_action(&"changes.undo_discard").menu_label, "Undo apply patch", "and so do menus")
	palette.close()
	expect(Actions.run_action(&"edit.undo"), "Undo runs")
	expect(await wait_until(func() -> bool: return _git(["status", "--porcelain"]).is_empty()),
			"Undo puts the working copy back: %s" % _git(["status", "--porcelain"]))

	# A mailbox: its commits, or only its changes.
	expect(await _pick(patches.path_join("series.mbox")), "the mailbox's form opens")
	var how: SegmentedControl = form.field("how") as SegmentedControl
	expect(how != null and how.value() == "commits", "a mailbox starts As commits")
	expect_eq(form.item_texts(), PackedStringArray(["Edit a", "Add c", "a.txt", "c.txt"]),
			"it lists the commits, then the files")
	expect_eq(form.get_ok_button().text, "Apply 2 commits", "the button counts the commits")
	how.choice_button("changes").pressed.emit()
	expect_eq(form.get_ok_button().text, "Apply", "Changes only applies the files")
	expect_eq(form.item_texts(), PackedStringArray(["a.txt", "c.txt"]), "and lists only them")
	how = form.field("how") as SegmentedControl
	how.choice_button("commits").pressed.emit()
	expect_eq(form.get_ok_button().text, "Apply 2 commits", "back to As commits")
	# An edit to one of its files blocks commits.
	write_file(_repo.path_join("a.txt"), A + "local\n")
	form.hide()
	_session.refresh()
	expect(await wait_until(func() -> bool: return _changed("a.txt")), "the status sees the edit")
	expect(await _pick(patches.path_join("series.mbox")), "the form opens again")
	expect_eq(_flow.notes(), PackedStringArray(["Commit or shelve your edits to its files first"]),
			"it says why it cannot commit: %s" % [_flow.notes()])
	expect(form.get_ok_button().disabled, "Apply is greyed")
	expect(_flow.file_facts("a.txt").has("edited"), "a.txt is marked edited: %s" % [_flow.file_facts("a.txt")])
	form.hide()
	_git(["checkout", "--", "a.txt"])
	_session.refresh()
	expect(await wait_until(func() -> bool: return _git(["status", "--porcelain"]).is_empty()), "the edit is gone")
	expect(await _pick(patches.path_join("series.mbox")), "the form opens a third time")
	expect(not form.get_ok_button().disabled, "Apply is available")
	expect(form.submit(), "Apply 2 commits runs")
	expect(await wait_until(func() -> bool: return _git(["log", "-1", "--format=%s"]) == "Add c"), "both commits land")
	expect_eq(_git(["log", "-2", "--format=%s"]), "Add c\nEdit a", "in order")
	var box: CommitBox = page.changes().commit_box()
	expect(await wait_until(func() -> bool: return box.undo_text() == "Applied 2 patches"),
			"the strip says what landed: %s" % box.undo_text())
	expect(_session.undo_rebase() >= 0, "the strip's Undo runs")
	expect(await wait_until(func() -> bool: return _git(["rev-parse", "HEAD"]) == base), "Undo takes both back")

	# A patch that needs a 3-way merge.
	expect(await _pick(patches.path_join("conflict.diff")), "the conflicting patch's form opens")
	expect_eq(form.get_ok_button().text, "Apply with conflicts", "it offers to apply with conflicts")
	expect_eq(_flow.notes(), PackedStringArray(["Doesn't apply cleanly: 1 file to resolve"]), "it counts the conflicts")
	expect(_flow.file_facts("b.txt").has("conflict"), "b.txt will conflict: %s" % [_flow.file_facts("b.txt")])
	expect(form.submit(), "Apply with conflicts runs")
	expect(await wait_until(func() -> bool: return read_file(_repo.path_join("b.txt")).contains("<<<<<<<")),
			"b.txt has conflict markers")
	expect(await wait_until(func() -> bool: return Actions.get_action(&"edit.undo").menu_label == "Undo apply patch"),
			"Undo is offered")
	expect(Actions.run_action(&"edit.undo"), "Undo runs")
	expect(await wait_until(func() -> bool: return _git(["status", "--porcelain"]).is_empty()),
			"Undo restores b.txt and the index: %s" % _git(["status", "--porcelain"]))

	# Not a patch: a toast, no form.
	var toasts: Toasts = main.toasts()
	toasts.close_all()
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"repo.apply_patch")), "Apply patch… is available again")
	page.ops().apply_patch(PackedStringArray([patches.path_join("notes.txt")]))
	expect(await wait_until(func() -> bool: return not _flow.checking()), "the check ends")
	expect(not form.visible, "no form for a file that is not a patch")
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has("Cannot apply the patch")),
			"a toast says it is not a patch: %s" % [toasts.toast_texts()])

	# `git am` stopping: the banner shows the step and subject, and Skip.
	expect(await _pick(patches.path_join("stop.mbox")), "the stopping mailbox's form opens")
	# The form follows the status, which may still be catching up with Undo.
	expect(await wait_until(func() -> bool: return not form.get_ok_button().disabled),
			"Apply 2 commits is available: %s %s" % [form.error_text(), _session.patch_check()])
	expect_eq(form.get_ok_button().text, "Apply 2 commits", "As commits counts them even when one stops")
	expect_eq(_flow.notes(), PackedStringArray(["Doesn't apply cleanly: 1 file to resolve"]), "it says one will conflict")
	expect(form.submit(), "Apply 2 commits runs")
	expect(await wait_until(func() -> bool: return _session.operation() == "am"), "git am stops")
	var view: WorktreeView = page.active_view()
	expect(await wait_until(func() -> bool: return view.banner_text().contains("2 / 2")),
			"the banner shows the step: %s" % view.banner_text())
	expect(view.banner_text().contains("Change b"), "and the subject: %s" % view.banner_text())
	expect(Actions.is_enabled(&"operation.skip"), "Skip this commit is offered")
	expect(Actions.is_enabled(&"operation.abort"), "and Abort")
	expect(not Actions.is_enabled(&"repo.apply_patch"), "Apply patch… waits for the operation")
	expect(Actions.run_action(&"operation.skip"), "Skip runs")
	expect(await wait_until(func() -> bool: return _session.operation().is_empty()), "skipping the last commit ends git am")
	expect_eq(_git(["log", "-1", "--format=%s"]), "Add d", "the first commit stays")
	ApplyPatchFlow.picker = Callable()
	Core.set_last_patch_folder(saved_folder)
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


## Whether the status lists `path` as changed.
func _changed(path: String) -> bool:
	for change: Dictionary in _session.status().get("changes", []):
		if String(change.get("path", "")) == path:
			return true
	return false


## Picks `file` through the flow and waits for its form.
func _pick(file: String) -> bool:
	ApplyPatchFlow.picker = func(_folder: String, picked: Callable) -> void:
		picked.call(PackedStringArray([file]))
	if not await wait_until(func() -> bool: return Actions.is_enabled(&"repo.apply_patch")):
		print("apply_patch_smoke: Apply patch… stays greyed: %s" % _session.apply_patch_block())
		return false
	if not Actions.run_action(&"repo.apply_patch"):
		return false
	return await wait_until(func() -> bool: return not _flow.checking() and _flow.form().visible)


func _build_repo(repo: String, patches: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	DirAccess.make_dir_recursive_absolute(patches)
	_git(["init", "-q", "-b", "main"])
	write_file(repo.path_join("a.txt"), A)
	write_file(repo.path_join("b.txt"), B)
	_commit("Base")
	_git(["checkout", "-q", "-b", "topic"])
	write_file(repo.path_join("a.txt"), A.replace("2\n", "two\n"))
	_commit("Edit a")
	write_file(repo.path_join("c.txt"), "c\n")
	_commit("Add c")
	write_file(patches.path_join("series.mbox"), _git(["format-patch", "--stdout", "main..topic"], false))
	write_file(patches.path_join("plain.diff"), _git(["diff", "main", "topic"], false))
	_git(["checkout", "-q", "-b", "stop", "main"])
	write_file(repo.path_join("d.txt"), "d\n")
	_commit("Add d")
	write_file(repo.path_join("b.txt"), B.replace("b1", "B1"))
	_commit("Change b")
	write_file(patches.path_join("stop.mbox"), _git(["format-patch", "--stdout", "main..stop"], false))
	write_file(patches.path_join("conflict.diff"), _git(["diff", "stop~1", "stop"], false))
	_git(["checkout", "-q", "main"])
	_git(["branch", "-q", "-D", "topic", "stop"])
	write_file(repo.path_join("b.txt"), B.replace("b1", "bee"))
	_commit("Bee")
	write_file(patches.path_join("notes.txt"), "Just some notes.\n")


func _commit(message: String) -> void:
	_git(["add", "."])
	_git(["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", message])


## Runs git in the repository and returns its output (trimmed unless not
## `trim`).
func _git(args: PackedStringArray, trim: bool = true) -> String:
	var output: Array = []
	# Without optional locks: a status here must not lock the index the app writes.
	OS.execute("git", PackedStringArray(["--no-optional-locks", "-C", _repo]) + args, output, true)
	var text: String = String(output[0]) if not output.is_empty() else ""
	return text.strip_edges() if trim else text
