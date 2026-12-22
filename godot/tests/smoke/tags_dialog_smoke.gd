extends SmokeTest
## Repository → Tags… (UX.md Tags). With `--fixtures`, on a repository built
## for it with a remote: before a fetch, no chips and the Not fetched yet hint;
## after one, the chips (pushed, local, differs, the remote's on a tag only it
## has), the filter (name, message, tagger), the Show segment, the menus of a
## local and a remote-only tag, Push greyed on a differing tag with its reason,
## the toolbar (New, Push with its count only while a tag is local; no button
## row), the rows reloading after a push, and Enter showing the tag in History
## and closing the window.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const AUTHOR: PackedStringArray = ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com"]


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("tags_dialog_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("tags-window")
	_build_repo(fixtures, repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository opened")
	await _test_window(main, page, repo)
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _test_window(main: Main, page: RepoTab, repo: String) -> void:
	var session: RepoSession = page.session
	var dialog: TagsDialog = main.tags_dialog()
	expect(Actions.run_action(&"repo.tags"), "Repository → Tags… runs")
	expect(dialog.visible, "the window opens")
	expect(dialog.is_in_group(OwnedWindow.GROUP), "the window is kept above the main one")
	expect(await wait_until(func() -> bool: return dialog.rows().size() == 3),
			"the local tags are listed: %s" % ", ".join(dialog.rows()))

	# Before a fetch: what the remote has is unknown.
	expect(await wait_until(func() -> bool: return dialog.hint_text() == "Not fetched yet"),
			"the hint says so: %s" % dialog.hint_text())
	expect(not dialog.tool_button("push_all").visible, "Push hides")
	expect(dialog.tool_button("new").visible and dialog.tool_button("new").text == "New", "New is on the toolbar")
	expect(not dialog.get_ok_button().get_parent().visible, "there is no button row")
	for row: String in dialog.rows():
		expect(not row.contains("["), "no chip yet: %s" % row)
	expect(not Actions.is_enabled(&"tag.push_all"), "Push all tags is greyed in the Repository menu")
	expect_eq(Actions.get_action(&"tag.push_all").reason.call(), "Fetch to see origin's tags", "it says why")

	# The hint's Fetch: the chips and the tag only origin has.
	dialog.hint_button().pressed.emit()
	expect(await wait_until(func() -> bool: return dialog.rows().size() == 4),
			"the remote-only tag joins: %s" % ", ".join(dialog.rows()))
	expect_eq(dialog.hint_text(), "", "the hint goes")
	var rows: String = "\n".join(dialog.rows())
	expect(rows.contains("v1.0 [pushed] · Release one"), "an annotated pushed tag shows its message: %s" % rows)
	expect(rows.contains("v1.1 [local] · Second"), "a lightweight tag shows its commit's subject: %s" % rows)
	expect(rows.contains("moved [differs]"), "a tag origin has elsewhere differs: %s" % rows)
	expect(rows.contains("(muted) far [origin] · "), "a tag only origin has is muted with its chip: %s" % rows)
	expect(dialog.tool_button("push_all").visible, "Push shows: v1.1 is local")
	expect_eq((dialog.tool_button("push_all").get_child(0) as CountBadge).count, 1, "its badge counts v1.1")
	expect(Actions.is_enabled(&"tag.push_all"), "and in the Repository menu")

	# The filter: name, message, tagger.
	dialog.filter_field().set_text("release")
	expect_eq(_names(dialog), PackedStringArray(["v1.0"]), "the filter matches a message")
	dialog.filter_field().set_text("smoke")
	expect_eq(_names(dialog), PackedStringArray(["moved", "v1.0"]), "and a tagger (annotated tags)")
	dialog.filter_field().set_text("zzz")
	expect(dialog.rows().is_empty() and dialog.empty_state().visible, "no match shows the empty state")
	dialog.filter_field().set_text("")

	# Show.
	dialog.set_show("local")
	expect_eq(_names(dialog), PackedStringArray(["v1.1"]), "Not pushed lists the local tag")
	expect_eq(dialog.filter_field().options_badge().count, 1, "the options button counts it")
	dialog.set_show("remote")
	expect_eq(_names(dialog), PackedStringArray(["far"]), "Only on remote lists the remote's tag")
	dialog.set_show("all")
	expect_eq(dialog.rows().size(), 4, "All lists them all")

	# Menus.
	var at: Vector2 = Vector2(100, 100)
	expect(dialog.show_menu_of("v1.1", at), "a local tag's menu opens")
	var ids: Array[StringName] = dialog.menu().action_ids()
	for id: StringName in [&"tag.show_in_history", &"commit.checkout", &"branch.new", &"tag.push",
			&"tag.delete"]:
		expect(id in ids, "a local tag's menu has %s: %s" % [id, ids])
	expect(not (&"tag.push_all" in ids), "but not Push all tags (the toolbar's Push)")
	expect(not (&"tag.fetch" in ids) and not (&"tag.delete_remote" in ids), "but not a remote tag's items")
	dialog.menu().hide()
	expect(dialog.show_menu_of("far", at), "a remote-only tag's menu opens")
	ids = dialog.menu().action_ids()
	var kept: PackedStringArray = PackedStringArray()
	for id: StringName in ids:
		if id in [&"tag.fetch", &"tag.delete_remote", &"tag.delete", &"tag.push", &"commit.checkout"]:
			kept.append(String(id))
	expect_eq(kept, PackedStringArray(["tag.fetch", "tag.delete_remote"]),
			"a remote-only tag's menu fetches or deletes on origin")
	expect(dialog.menu().labels().has("Delete on origin…"), "Delete names origin: %s" % dialog.menu().labels())
	dialog.menu().hide()

	# Push greyed on the differing tag.
	var moved: Dictionary = {"type": "tag", "name": "refs/tags/moved", "short": "moved", "commit": "",
		"is_head": false, "upstream": ""}
	page.ref_scope(moved).call(func() -> bool:
		expect(not Actions.is_enabled(&"tag.push"), "Push is greyed on a tag origin has elsewhere")
		expect_eq(Actions.get_action(&"tag.push").reason.call(), "origin has moved at another commit", "it says why")
		return true)

	# A push reloads the rows; Push then hides.
	expect(session.push_tags(PackedStringArray(["v1.1"])) >= 0, "pushing v1.1 runs")
	expect(await wait_until(func() -> bool: return "\n".join(dialog.rows()).contains("v1.1 [pushed]")),
			"the row reads pushed: %s" % ", ".join(dialog.rows()))
	expect(await wait_until(func() -> bool: return not dialog.tool_button("push_all").visible),
			"Push hides: every tag is on origin")
	expect_eq(Actions.get_action(&"tag.push_all").reason.call(), "Every tag is on origin", "the menu says why")

	# Enter on v1.0: History selects its commit and the window closes.
	var tagged: String = _git(repo, ["rev-parse", "v1.0^{commit}"])
	dialog.list().select_key("v1.0")
	dialog.list().row_activated.emit(dialog.list().index_of("v1.0"))
	expect(not dialog.visible, "the window closes")
	expect(await wait_until(func() -> bool:
		return String(page.commit_target().get("hash", "")) == tagged), "History selects the tagged commit")


static func _names(dialog: TagsDialog) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for index: int in dialog.list().row_count():
		out.append(String(dialog.list().row(index)["key"]))
	out.sort()
	return out


## A repository with origin: v1.0 (annotated, pushed), v1.1 (lightweight,
## local), moved (pushed, then moved here) and far (only on origin, its
## commit here too: the fetch is told not to follow tags).
func _build_repo(fixtures: String, repo: String) -> void:
	var origin: String = fixtures.path_join("tags-window-origin.git")
	var other: String = fixtures.path_join("tags-window-other")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(fixtures, ["init", "-q", "--bare", "-b", "main", origin])
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["remote", "add", "origin", origin])
	_git(repo, ["config", "remote.origin.tagOpt", "--no-tags"])
	write_file(repo.path_join("a.txt"), "a\n")
	_commit(repo, "First")
	_git(repo, AUTHOR + PackedStringArray(["tag", "-a", "v1.0", "-m", "Release one\n\nThe first release."]))
	_git(repo, AUTHOR + PackedStringArray(["tag", "-a", "moved", "-m", "Moved later"]))
	_git(repo, ["push", "-q", "origin", "main", "v1.0", "moved"])
	write_file(repo.path_join("a.txt"), "b\n")
	_commit(repo, "Second")
	_git(repo, ["tag", "v1.1"])
	_git(repo, AUTHOR + PackedStringArray(["tag", "-f", "-a", "moved", "-m", "Moved later"]))
	_git(fixtures, ["clone", "-q", origin, other])
	_git(other, ["tag", "far", "main"])
	_git(other, ["push", "-q", "origin", "far"])


func _commit(dir: String, message: String) -> void:
	_git(dir, ["add", "-A"])
	_git(dir, AUTHOR + PackedStringArray(["commit", "-q", "-m", message]))


static func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
