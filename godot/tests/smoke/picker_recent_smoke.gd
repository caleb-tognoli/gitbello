extends SmokeTest
## The side picker's Recent commits (Compare's chips, File history's start
## chip) in a tab whose History never loaded: the picker reads HEAD's newest
## commits itself and lists them. Uses fixture `repo-29` read-only (its own:
## a session another test left open would have History loaded): `main`'s
## newest commit is "Improve app". Skipped without `--fixtures`.


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("picker_recent_smoke: no --fixtures, skipped")
		return
	var session: RepoSession = Core.open_session(fixtures.path_join("repo-29"))
	expect(session != null, "Core opens a session")
	if session == null:
		return
	add_child(session)
	# As a tab that opens on another view: History's graph waits for it.
	session.set_history_visible(false)
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository opens")
	expect_eq(session.graph_row_count(), 0, "History has loaded nothing")
	var anchor: Control = Control.new()
	add_child(anchor)
	var picker: ComparePicker = ComparePicker.new()
	picker.session = session
	add_child(picker)
	picker.open_below(anchor, false, "")
	expect(await wait_until(func() -> bool: return picker.row_labels().has("Improve app")),
			"the recent commits are listed: %s" % ", ".join(picker.row_labels()))
	expect_eq(session.graph_row_count(), 0, "without loading History")
	picker.hide()
	picker.queue_free()
	anchor.queue_free()
	Core.close_session(session)
	session.queue_free()
