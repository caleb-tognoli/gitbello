extends SmokeTest
## A tracked file another program keeps writing holds Changes' status: a line
## under the list header names it ("Waiting for app.txt to settle") until the
## writes stop, then goes. On fixture `repo-27` (app.txt's content is put
## back). Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("held_status_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-27")
	var file: String = repo.path_join("app.txt")
	var original: String = read_file(file)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.has_status()), "the status is read")
	var view: ChangesView = page.changes()
	expect(not view.held_bar().visible, "no line while nothing is being written")

	# Write the tracked file every 50 ms, as an editor's autosave or a tool would.
	var started: int = Time.get_ticks_msec()
	var n: int = 0
	while not view.held_bar().visible and Time.get_ticks_msec() - started < 8_000:
		write_file(file, "%swrite %d\n" % [original, n])
		n += 1
		await get_tree().create_timer(0.05).timeout
	expect(view.held_bar().visible, "the line shows while app.txt keeps changing")
	expect_eq(session.status_held_file(), "app.txt", "the session names the held file")
	expect_eq(view.held_text(), "Waiting for app.txt to settle", "the line names it")
	expect(view.held_bar().get_index() == view.list_header().get_index() + 1,
			"the line sits under the list header")

	# Quiet: the status runs and the line goes.
	write_file(file, original)
	expect(await wait_until(func() -> bool: return not view.held_bar().visible, 5_000),
			"the line goes once the writes stop")
	expect_eq(session.status_held_file(), "", "nothing is held any more")
	main.queue_free()
	await get_tree().process_frame
