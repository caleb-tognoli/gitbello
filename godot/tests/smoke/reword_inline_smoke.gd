extends SmokeTest
## Rewording in place (UX.md History editing) and the commit message's display
## (HISTORY.md Commit details): on an unpushed commit a click on the summary
## edits it, Escape cancels, an empty summary is refused, Shift+Enter opens the
## message, Ctrl+Enter rewords and History keeps the new commit selected; a
## pushed commit stays read-only with its reason. The message then shows its
## trailers apart, and a split too short for it cuts it after its last whole
## line with a "+N lines" chip: the wheel scrolls it, the chip's click fits it.
## Leaving an edit asks Reword / Discard / Cancel: another commit (Cancel goes
## back), another view (Discard, then Reword). Then a message's links: a web address and a hash, a click on a link not editing, the hash
## going to its commit. The app runs git.
## Uses fixture `repo-17`: on `main`, "Initial commit" and "Add app" are
## pushed, HEAD "Improve app" is not. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("reword_inline_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-17")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository opened")
	expect(await wait_until(func() -> bool:
		var oid: String = String(session.status().get("oid", ""))
		return not oid.is_empty() and not session.rewrite_messages(oid).is_empty()), "HEAD can be edited")
	var view: WorktreeView = page.active_view()
	var history: HistoryView = view.history()
	var details: CommitDetails = history.details()
	var header: CommitHeader = details.header()
	var head: String = String(session.status().get("oid", ""))
	var parent: String = String(session.rewrite_messages(head)["parent"])

	# A pushed commit stays read-only, and says why.
	view.show_in_history(parent, true)
	expect(await wait_until(func() -> bool: return header.commit_oid() == parent), "the pushed parent is shown")
	expect(not Actions.is_enabled(&"commit.reword_inline"), "no rewording in place on a pushed commit")
	expect_eq(Actions.get_action(&"commit.reword_inline").disabled_reason(), "Pushed: use Reword commit…",
			"it says why")
	expect(not header.can_edit(), "the header is read-only")
	_click(header.summary_label())
	expect(not header.is_editing(), "a click only selects text")

	# HEAD: a click edits the summary; Escape cancels.
	view.show_in_history(head, true)
	expect(await wait_until(func() -> bool: return header.commit_oid() == head and header.can_edit()),
			"HEAD can be reworded in place")
	_click(header.summary_label())
	expect(header.is_editing(), "a click on the summary edits it")
	expect(header.summary_edit().visible and not header.summary_label().visible, "the field stands in for it")
	expect_eq(header.summary_edit().text, "Improve app", "with the subject")
	expect(not header.body_edit().visible, "a commit without a message shows no message field")
	_key(header.summary_edit(), KEY_ESCAPE)
	expect(not header.is_editing() and header.summary_label().visible, "Escape cancels")

	# An empty summary is refused; Shift+Enter opens the message; Ctrl+Enter
	# rewords, and History keeps the new commit selected.
	_click(header.summary_label())
	header.summary_edit().text = "  "
	_key(header.summary_edit(), KEY_ENTER)
	expect(header.is_editing(), "an empty summary is refused")
	expect_eq(header.summary_edit().placeholder_text, "Enter a summary.", "it says what is missing")
	header.summary_edit().text = "Improve app in place"
	_key(header.summary_edit(), KEY_ENTER, false, true)
	expect(header.body_edit().visible, "Shift+Enter opens the message")
	expect(await wait_until(func() -> bool: return header.body_edit().has_focus()), "and moves into it")
	header.body_edit().text = "Why it changed.\n\n- one\n- two\n\nSigned-off-by: Me <me@example.com>"
	expect(header.is_dirty(), "the edit is unsaved")
	_key(header.body_edit(), KEY_ENTER)
	expect(header.is_editing(), "Enter in the message is a new line")
	_key(header.body_edit(), KEY_ENTER, true)
	expect(not header.is_editing(), "Ctrl+Enter rewords")
	expect(await wait_until(func() -> bool:
		var now: String = String(session.status().get("oid", ""))
		return now != head and String(session.rewrite_messages(now).get("summary", "")) == "Improve app in place"),
			"HEAD was reworded")
	var reworded: String = String(session.status().get("oid", ""))
	expect(await wait_until(func() -> bool: return String(session.undoable_commit().get("rewrite_oid", "")) == reworded),
			"the undo strip knows the new commit")
	expect(await wait_until(func() -> bool:
		return header.commit_oid() == reworded and String(page.commit_target().get("hash", "")) == reworded),
			"History selects it")
	expect_eq(header.summary_text(), "Improve app in place", "the header shows the new summary")

	# The message: bullets, then the trailers apart (the raw text kept).
	expect(header.body_text().ends_with("Signed-off-by: Me <me@example.com>"), "the message as written: %s" % header.body_text())
	expect_eq(header.shown_body(), "Why it changed.\n\n• one\n• two\n\nSigned-off-by Me <me@example.com>",
			"bullets, then the trailer block")
	history.search_field().set_text("example")
	expect(await wait_until(func() -> bool: return header.body_marks().size() == 1), "a match in a trailer is marked")
	history.search_field().set_text("")

	# A split too short for the message cuts it at its last whole line.
	details.split_offset = 0
	details.clamp_split_offset()
	expect(await wait_until(func() -> bool: return header.is_cut()), "a message without room is cut")
	expect_eq([header.cut_text(), header.more_button().text], ["Why it changed. …", "+3 lines"], "its first line and the rest")
	expect_eq(header.more_button().tooltip_text, "Show message", "the chip says what its click does")
	expect(not header.body_label().scroll_active, "a cut message does not scroll")
	for step: int in 30:
		if header.more_button().text != "+3 lines":
			break
		details.split_offset += 4
		await get_tree().process_frame
		await get_tree().process_frame
	expect_eq([header.cut_text(), header.more_button().text], ["Why it changed.\n\u200b\n• one …", "+2 lines"],
			"more room, fewer lines left out")
	# The wheel scrolls it where it is; the chip's click fits it.
	var wheel: InputEventMouseButton = InputEventMouseButton.new()
	wheel.button_index = MOUSE_BUTTON_WHEEL_DOWN
	wheel.pressed = true
	header.body_label().gui_input.emit(wheel)
	expect(not header.is_cut() and header.body_label().scroll_active, "the wheel scrolls the whole message")
	var low: int = details.split_offset
	header.fit_body()
	expect(await wait_until(func() -> bool: return not header.is_cut() and not header.body_label().scroll_active),
			"the message fits, without a scroll bar")
	expect(details.split_offset > low, "the split grew: %d" % details.split_offset)
	details.split_offset = 0
	details.clamp_split_offset()
	expect(await wait_until(func() -> bool: return header.is_cut()), "made short again, it is cut again")
	for pressed: bool in [true, false]:
		var click: InputEventMouseButton = InputEventMouseButton.new()
		click.button_index = MOUSE_BUTTON_LEFT
		click.pressed = pressed
		click.position = header.more_button().get_global_rect().get_center()
		click.global_position = click.position
		get_viewport().push_input(click, true)
	expect(await wait_until(func() -> bool: return not header.is_cut()), "the chip's click fits it")
	expect(not header.is_editing(), "and edits nothing")

	# Leaving an edit asks: another commit (Cancel goes back to the edit).
	parent = String(session.rewrite_messages(reworded)["parent"])
	_click(header.summary_label())
	header.summary_edit().text = "Improve app again"
	view.show_in_history(parent, true)
	expect(await wait_until(func() -> bool: return history.leave_dialog() != null), "another commit asks first")
	expect(history.leave_dialog().question_text().contains("Improve app in place"), "naming the commit: %s"
			% history.leave_dialog().question_text())
	history.answer_leave("cancel")
	expect(await wait_until(func() -> bool: return String(page.commit_target().get("hash", "")) == reworded),
			"Cancel goes back to the edited commit")
	expect(header.is_dirty(), "with the edit kept")
	# A reload clears the list for a moment: no question, the edit stays.
	history.commit_list().select_only(-1)
	expect(history.leave_dialog() == null, "a cleared selection asks nothing")
	history.commit_list().select_only(session.graph_find_commit(reworded))
	expect(history.leave_dialog() == null and header.is_dirty(), "the edit stays through a reload")
	# Another view: Discard drops it.
	view.show_view(WorktreeView.View.CHANGES)
	expect(await wait_until(func() -> bool: return history.leave_dialog() != null), "another view asks first")
	expect(view.has_unsaved_edits(), "the worktree counts the edit as unsaved")
	history.answer_leave("discard")
	expect(await wait_until(func() -> bool: return view.view == WorktreeView.View.CHANGES), "Discard leaves")
	expect(not header.is_editing(), "without the edit")
	expect_eq(String(session.status().get("oid", "")), reworded, "and without rewording")
	# Reword rewords, then leaves.
	view.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool: return header.commit_oid() == reworded and header.can_edit()),
			"back in History")
	_click(header.body_label())
	expect(header.body_edit().has_focus() or await wait_until(func() -> bool: return header.body_edit().has_focus()),
			"a click on the message edits it")
	header.summary_edit().text = "Improve app at last"
	view.show_view(WorktreeView.View.CHANGES)
	expect(await wait_until(func() -> bool: return history.leave_dialog() != null), "it asks again")
	history.answer_leave("ok")
	expect(await wait_until(func() -> bool:
		return String(session.rewrite_messages(String(session.status().get("oid", ""))).get("summary", "")) \
				== "Improve app at last"), "Reword rewords")
	expect(await wait_until(func() -> bool: return view.view == WorktreeView.View.CHANGES), "then leaves")
	await _check_links(view, header, parent)
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


## Links in the message (HISTORY.md Commit details): HEAD reworded to
## name a web page and its parent's short hash shows both as links; a click
## on a link opens it instead of editing; the hash goes to the parent.
func _check_links(view: WorktreeView, header: CommitHeader, parent: String) -> void:
	view.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool: return header.can_edit()), "HEAD is editable again")
	_click(header.summary_label())
	header.body_edit().text = "See https://example.test/notes and %s." % parent.substr(0, 10)
	header.submit_edit()
	var kinds: Callable = func() -> PackedStringArray:
		var out: PackedStringArray = PackedStringArray()
		for link: Dictionary in header.body_links():
			out.append(String(link["kind"]))
		return out
	expect(await wait_until(func() -> bool: return kinds.call() == PackedStringArray(["url", "commit"])),
			"the message shows a web link and a commit link: %s" % ", ".join(kinds.call()))
	var links: Array[Dictionary] = header.body_links()
	expect_eq(String(links[0]["target"]), "https://example.test/notes", "the address as written")
	expect_eq(String(links[1]["target"]), parent, "the short hash names the parent")
	var opened: Array[String] = []
	var open_url: Callable = RepoOps.open_url
	RepoOps.open_url = func(url: String) -> void: opened.append(url)
	header.body_label().meta_hover_started.emit(links[0])
	_click(header.body_label())
	expect(not header.is_editing(), "a click on a link does not edit")
	header.body_label().meta_clicked.emit(links[0])
	expect_eq(opened, ["https://example.test/notes"] as Array[String], "it opens the page")
	RepoOps.open_url = open_url
	header.body_label().meta_hover_ended.emit(links[0])
	header.body_label().meta_clicked.emit(links[1])
	expect(await wait_until(func() -> bool: return header.commit_oid() == parent), "the hash shows its commit")


## A left click on `label` as the mouse makes it.
func _click(label: Control) -> void:
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	click.position = Vector2(4, 4)
	label.gui_input.emit(click)


## A key press in `field` (with the command key, or Shift).
func _key(field: Control, keycode: Key, command: bool = false, shift: bool = false) -> void:
	var key: InputEventKey = InputEventKey.new()
	key.keycode = keycode
	key.pressed = true
	key.shift_pressed = shift
	if command:
		if OS.get_name() == "macOS":
			key.meta_pressed = true
		else:
			key.ctrl_pressed = true
	field.gui_input.emit(key)
