extends SmokeTest
## Repository → Remotes… (UX.md Remotes). With `--fixtures`, on a repository
## built for it with two local remotes: the rows (default chip, the push URL
## after ↑, the host icon), Add on the toolbar and no button row, the
## filter (name, URL, no match), a row's menu (and no Open on <host> for a
## local path), the `remote_repo` target leaving other actions alone, Fetch
## on a row with its age then, Push URL… set through its form and cleared, a rename keeping
## the row selected under its new name, Add fetching the new remote at once,
## a failed Add keeping the remote with Change URL… as the toast's fix,
## Enter opening Change URL… and Delete opening Remove….

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const AUTHOR: PackedStringArray = ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com"]
const FORK: String = "git@example.com:me/fork.git"


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("remotes_dialog_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("remotes-window")
	_build_repo(fixtures, repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository opened")
	await _test_window(main, page, fixtures, repo)
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _test_window(main: Main, page: RepoTab, fixtures: String, repo: String) -> void:
	var session: RepoSession = page.session
	var ops: RepoOps = page.ops()
	var dialog: RemotesDialog = main.remotes_dialog()
	expect(Actions.run_action(&"repo.remotes"), "Repository → Remotes… runs")
	expect(dialog.visible, "the window opens")
	expect(dialog.is_in_group(OwnedWindow.GROUP), "the window is kept above the main one")
	var origin: String = fixtures.path_join("remotes-window-origin.git")
	var upstream: String = fixtures.path_join("remotes-window-upstream.git")
	expect(await wait_until(func() -> bool: return dialog.rows().size() == 2),
			"both remotes are listed: %s" % ", ".join(dialog.rows()))
	var rows: String = "\n".join(dialog.rows())
	expect(rows.contains("origin [default] · %s  ↑ %s" % [origin, FORK]),
			"origin: default, its push URL after ↑: %s" % rows)
	expect(rows.contains("upstream · %s · " % upstream) and not rows.contains("upstream [default]"),
			"upstream: its URL alone: %s" % rows)
	expect_eq(StringName(dialog.list().row(0)["icon"]), &"GitRemote", "a local path has the remote icon")
	expect_eq(RemotesDialog.host_icon("GitHub"), &"HostGitHub", "a GitHub remote has GitHub's")
	expect_eq(RemotesDialog.host_icon("Azure DevOps"), &"HostAzureDevOps", "names with spaces too")
	expect(dialog.tool_button("add").visible and dialog.tool_button("add").text == "Add", "Add is on the toolbar")
	expect(not dialog.get_ok_button().get_parent().visible, "there is no button row")
	var tip: String = dialog._tooltip(dialog.list().index_of("origin"))
	expect(tip.contains("Push: " + FORK) and tip.contains("Default: pushes"), "the card names both URLs: %s" % tip)

	# The filter: name and URLs.
	dialog.filter_field().set_text("fork")
	expect_eq(_names(dialog), PackedStringArray(["origin"]), "the filter matches a push URL")
	dialog.filter_field().set_text("UPSTREAM")
	expect_eq(_names(dialog), PackedStringArray(["upstream"]), "and a name, any case")
	dialog.filter_field().set_text("zzz")
	expect(dialog.rows().is_empty() and dialog.empty_state().visible, "no match shows the empty state")
	dialog.filter_field().set_text("")
	expect_eq(dialog.rows().size(), 2, "cleared, both show")

	# A row's menu.
	var at: Vector2 = Vector2(100, 100)
	expect(dialog.show_menu_of("upstream", at), "a remote's menu opens")
	var ids: Array[StringName] = dialog.menu().action_ids()
	for id: StringName in [&"remote.fetch", &"remote.change_url", &"remote.push_url", &"remote.rename",
			&"remote.copy_url", &"remote.remove"]:
		expect(id in ids, "the menu has %s: %s" % [id, ids])
	expect(not (&"remote.open_web" in ids) and not (&"remote.web_host_auto" in ids),
			"no Open on <host> or Web pages ▸ for a local path")
	expect_eq(dialog.menu().labels(), PackedStringArray(["Fetch", "Change URL…", "Push URL…", "Rename…",
		"Copy URL", "Remove…"]), "its labels")
	dialog.menu().hide()
	# The remote_repo target leaves the ref actions that do not know it alone.
	page.ref_scope({"type": "remote_repo", "name": "upstream", "short": "upstream"}).call(func() -> bool:
		for id: StringName in [&"branch.delete", &"branch.delete_remote", &"tag.push", &"tag.delete",
				&"branch.checkout", &"branch.rename", &"tag.fetch", &"branch.open_web"]:
			expect(not Actions.is_enabled(id), "%s is off on a remote row" % id)
		expect(Actions.is_enabled(&"remote.fetch"), "a remote's Fetch is on")
		return true)
	expect(not Actions.is_enabled(&"remote.fetch"), "outside the window Fetch remote is off")
	expect_eq(Actions.get_action(&"remote.fetch").reason.call(), "Select a remote in Remotes…", "it says why")

	# Fetch on a row: upstream's branch arrives.
	_run_on(page, "upstream", &"remote.fetch")
	expect(await wait_until(func() -> bool:
		return _git(repo, ["for-each-ref", "refs/remotes/upstream/feature"]) != ""),
			"Fetch brings upstream's branch")
	expect(await wait_until(func() -> bool: return session.seconds_since_fetch("upstream") >= 0),
			"when upstream was fetched is known")
	expect_eq(session.seconds_since_fetch("origin"), -1, "origin was not fetched")
	expect(await wait_until(func() -> bool:
		return "\n".join(dialog.rows()).contains("upstream · %s · now" % upstream)),
			"its row shows the age: %s" % ", ".join(dialog.rows()))
	expect(dialog._tooltip(dialog.list().index_of("upstream")).contains("Fetched"), "and its card")

	# Push URL…: set through its form, then cleared.
	_run_on(page, "upstream", &"remote.push_url")
	var form: FormDialog = ops.form()
	expect(form.visible, "Push URL… opens its form")
	var line: LineEdit = form.field("url") as LineEdit
	expect_eq(line.text, "", "empty while pushes use the fetch URL")
	expect_eq(line.placeholder_text, upstream, "the fetch URL as its placeholder")
	line.text = "git@example.com:me/up.git"
	expect(form.submit(), "Save")
	expect(await wait_until(func() -> bool: return "\n".join(dialog.rows()).contains("↑ git@example.com:me/up.git")),
			"the row shows the push URL: %s" % ", ".join(dialog.rows()))
	_run_on(page, "upstream", &"remote.push_url")
	line = ops.form().field("url") as LineEdit
	expect_eq(line.text, "git@example.com:me/up.git", "the form shows it")
	line.text = ""
	expect(ops.form().submit(), "Save empty")
	expect(await wait_until(func() -> bool: return not "\n".join(dialog.rows()).contains("me/up.git")),
			"cleared: %s" % ", ".join(dialog.rows()))
	expect_eq(_git(repo, ["config", "--get-all", "remote.upstream.pushurl"]), "", "no pushurl is left")

	# Renaming the selected remote keeps it selected.
	dialog.list().select_key("upstream")
	ops.rename_remote("upstream")
	(ops.form().field("name") as LineEdit).text = "theirs"
	expect(ops.form().submit(), "Rename")
	expect(await wait_until(func() -> bool: return dialog.list().selected_key() == "theirs"),
			"the renamed remote stays selected: %s" % dialog.list().selected_key())

	# Add… fetches the new remote at once.
	var extra: String = fixtures.path_join("remotes-window-extra.git")
	expect(Actions.is_enabled(&"remote.add"), "Add remote… is on")
	dialog.tool_button("add").pressed.emit()
	form = ops.form()
	expect(form.visible, "Add opens its form")
	(form.field("name") as LineEdit).text = "extra"
	(form.field("url") as LineEdit).text = extra
	expect(form.submit(), "Add")
	expect(await wait_until(func() -> bool:
		return _git(repo, ["for-each-ref", "refs/remotes/extra/main"]) != ""), "its branches are fetched")
	expect(await wait_until(func() -> bool: return _names(dialog).has("extra")), "the row is listed")

	# A failed fetch keeps the remote, and the toast offers Change URL….
	var nowhere: String = fixtures.path_join("remotes-window-nowhere.git")
	var failed: int = session.add_remote("gone", nowhere)
	expect(failed >= 0, "adding a remote that is not there runs")
	expect(await wait_until(func() -> bool: return _names(dialog).has("gone")), "the remote stays")
	var fixes: Array[Dictionary] = main._error_fixes(repo, {"kind": "other",
		"command": "fetch --progress --prune gone"})
	expect(fixes.size() == 1 and String(fixes[0]["label"]) == "Change URL…", "the toast's fix: %s" % [fixes])

	# Enter changes the URL; Delete asks to remove.
	dialog.list().select_key("gone")
	dialog.list().row_activated.emit(dialog.list().index_of("gone"))
	expect(ops.form().visible and (ops.form().field("url") as LineEdit).text == nowhere,
			"Enter opens Change URL… on it")
	ops.form().hide()
	var delete: InputEventKey = InputEventKey.new()
	delete.keycode = KEY_DELETE
	delete.pressed = true
	dialog.list().grab_focus()
	dialog.list()._gui_input(delete)
	expect(ops.confirm_dialog().visible, "Delete asks to remove it")
	expect(ops.confirm_dialog().question_text().contains("gone"), "naming it: %s" % ops.confirm_dialog().question_text())
	ops.confirm_dialog().hide()
	dialog.hide()


## Runs action `id` on remote `remote_name` as its row's menu would.
static func _run_on(page: RepoTab, remote_name: String, id: StringName) -> void:
	page.ref_scope({"type": "remote_repo", "name": remote_name, "short": remote_name}).call(func() -> bool:
		Actions.run_action(id)
		return true)


static func _names(dialog: RemotesDialog) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for index: int in dialog.list().row_count():
		out.append(String(dialog.list().row(index)["key"]))
	out.sort()
	return out


## A repository with origin (pushed, with a push URL elsewhere) and
## upstream (a branch `feature` of its own, not fetched yet), and a third
## bare repository for Add.
func _build_repo(fixtures: String, repo: String) -> void:
	var origin: String = fixtures.path_join("remotes-window-origin.git")
	var upstream: String = fixtures.path_join("remotes-window-upstream.git")
	var extra: String = fixtures.path_join("remotes-window-extra.git")
	var scratch: String = fixtures.path_join("remotes-window-scratch")
	DirAccess.make_dir_recursive_absolute(repo)
	for bare: String in [origin, upstream, extra]:
		_git(fixtures, ["init", "-q", "--bare", "-b", "main", bare])
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("a.txt"), "a\n")
	_git(repo, ["add", "-A"])
	_git(repo, AUTHOR + PackedStringArray(["commit", "-q", "-m", "First"]))
	_git(repo, ["remote", "add", "origin", origin])
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_git(repo, ["push", "-q", extra, "main"])
	_git(repo, ["push", "-q", upstream, "main"])
	_git(repo, ["config", "remote.origin.pushurl", FORK])
	_git(repo, ["remote", "add", "upstream", upstream])
	_git(fixtures, ["clone", "-q", upstream, scratch])
	_git(scratch, ["switch", "-q", "-c", "feature"])
	_git(scratch, AUTHOR + PackedStringArray(["commit", "-q", "--allow-empty", "-m", "Feature"]))
	_git(scratch, ["push", "-q", "origin", "feature"])


static func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
