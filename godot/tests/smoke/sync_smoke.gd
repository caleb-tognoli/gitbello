extends SmokeTest
## The Sync button. The fixture's remote has a
## commit `repo-8` has not fetched, so after a fetch `main` has diverged:
## Sync (with the default ff-only pulls) offers merge or rebase on a toast,
## the rebase choice pulls then pushes, showing its progress on the button,
## and ends without a success toast (the button shows the result). Also: a
## fetch from the keyboard shows a progress toast, branches in the palette,
## a missing terminal reported as a toast, and Push tag offered for a tag the
## remote lacks, not once it is pushed; Commit and push from the commit
## button's ▾ and Ctrl+Shift+Enter. Uses fixture `repo-8`. Skipped
## without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("sync_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-8")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.can_push() and session.can_fetch()),
			"the repository is ready to sync")
	var button: BigButton = page.active_view().sync_button()
	expect(await wait_until(func() -> bool: return button.text == "Push" and button.counts().ahead == 1),
			"Sync shows the commit to push: %s" % button.text)

	# Ctrl+Shift+R fetches; with no button behind it, a progress toast shows it.
	var toasts: Toasts = main.toasts()
	press("Ctrl+Shift+R")
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has("Fetching repo-8…")),
			"a progress toast shows the fetch: %s" % [toasts.toast_texts()])
	expect(await wait_until(func() -> bool: return _behind(session) == 1), "the fetch found one commit to pull")
	expect(await wait_until(func() -> bool: return not toasts.toast_texts().has("Fetching repo-8…")),
			"the progress toast goes when the fetch ends")
	expect(await wait_until(func() -> bool: return button.text == "Sync" and button.counts().ahead == 1 \
			and button.counts().behind == 1),
			"Sync shows both directions: %s" % button.text)

	# Sync ▾ compares the branch with its upstream, commit by commit.
	expect(Actions.is_visible(&"sync.compare_versions") and Actions.is_enabled(&"sync.compare_versions"),
			"Sync ▾ offers Compare versions")
	expect_eq(page.active_view().ops().versions_sides(), {"old": "main", "new": "origin/main"},
			"from the branch to the upstream")

	# Sync on diverged branches with ff-only pulls: merge or rebase, then push.
	expect(Actions.run_action(&"sync.sync", button), "Sync runs")
	expect(await wait_until(func() -> bool: return "Pull and rebase" in toasts.fix_labels()),
			"a diverged sync offers merge or rebase: %s" % [toasts.fix_labels()])
	expect("Pull and merge" in toasts.fix_labels(), "merge is offered too")
	var busy_seen: Array[bool] = [false]
	var watch: Callable = func(_job: int, _label: String) -> void:
		busy_seen[0] = busy_seen[0] or button.is_busy()
	session.job_started.connect(watch)
	expect(toasts.press_fix("Pull and rebase"), "the rebase choice can be pressed")
	expect(button.is_busy(), "the button shows the job it started")
	expect(await wait_until(func() -> bool: return _behind(session) == 0 and _ahead(session) == 0),
			"rebased and pushed: ahead %d, behind %d" % [_ahead(session), _behind(session)])
	session.job_started.disconnect(watch)
	expect(FileAccess.file_exists(repo.path_join("remote.txt")), "the remote's file arrived")
	expect_eq(read_file(repo.path_join("app.txt")), "local edit\n", "local changes survived the pull")
	expect(await wait_until(func() -> bool: return not button.is_busy() and button.text == "Fetch"),
			"Sync has nothing left but fetching: %s" % button.text)
	expect_eq(toasts.toast_count(), 0, "the button shows the result, so no success toast repeats it")

	# Amending a pushed commit on main (a shared branch): Sync asks, with
	# Force push as a third choice, and the confirmation names the rewrite.
	var ops: RepoOps = page.active_view().ops()
	await _commit_and_push(repo, session, button, "main.txt")
	expect(await wait_until(func() -> bool: return _ahead(session) == 0 and not button.is_busy()), "main is pushed")
	_git(repo, ["commit", "--amend", "--quiet", "-m", "main work, amended"])
	session.refresh()
	expect(await wait_until(func() -> bool: return session.upstream_rewrite().get("shared", false) == true),
			"the amend is a rewrite of a shared branch: %s" % [session.upstream_rewrite()])
	expect_eq(button.text, "Sync", "a shared branch keeps Sync")
	expect_eq(ops.versions_sides(), {"old": "origin/main", "new": "main"}, "a rewrite compares the upstream with it")
	expect(Actions.run_action(&"sync.sync", button), "Sync runs on the rewritten main")
	expect(await wait_until(func() -> bool: return "Force push…" in toasts.fix_labels()),
			"the toast offers Force push: %s" % [toasts.fix_labels()])
	expect("Pull and rebase" in toasts.fix_labels() and "Pull and merge" in toasts.fix_labels(),
			"merge and rebase stay offered")
	expect(toasts.toast_texts().has("You rewrote pushed commits on main"), "the toast says why: %s" % [toasts.toast_texts()])
	expect(toasts.press_fix("Force push…"), "Force push can be pressed")
	await _confirm_force_push(ops, session)

	# On a branch of your own, the button itself becomes Force push.
	_git(repo, ["switch", "--quiet", "-c", "topic/amend"])
	session.refresh()
	expect(await wait_until(func() -> bool: return button.text == "Publish branch"), "the new branch can be published")
	await _commit_and_push(repo, session, button, "topic.txt")
	expect(await wait_until(func() -> bool: return button.text == "Fetch" and not button.is_busy()),
			"the topic branch is published: %s" % button.text)
	_git(repo, ["commit", "--amend", "--quiet", "-m", "topic work, amended"])
	session.refresh()
	expect(await wait_until(func() -> bool: return button.text == "Force push"),
			"an amended pushed commit makes Sync a force push: %s" % button.text)
	expect(button.counts().ahead == 1 and button.counts().behind == 1, "the counts stay on the button")
	expect(button.tooltip_text.contains("Replaces 1 rewritten commit on"), "the tooltip says why: %s" % button.tooltip_text)
	expect(Actions.run_action(&"sync.sync", button), "Sync runs the force push")
	await _confirm_force_push(ops, session)
	expect(await wait_until(func() -> bool: return button.text == "Fetch" and not button.is_busy()),
			"nothing left to sync: %s" % button.text)
	_git(repo, ["switch", "--quiet", "main"])
	session.refresh()
	expect(await wait_until(func() -> bool: return session.current_branch() == "main" and _head_ref(session) == "main"),
			"back on main")
	await _commit_push(main, page, session)

	# The palette lists branches to check out.
	press("Ctrl+K")
	var palette: CommandPalette = main.palette()
	expect(await wait_until(func() -> bool: return palette.visible), "Ctrl+K opens the palette")
	expect("Check out: feature/login" in palette.visible_labels(), "branches are in the palette: %s" % [palette.visible_labels()])
	expect(not ("Check out: main" in palette.visible_labels()), "the checked-out branch is not")
	palette.close()

	# The smoke config's terminal does not exist: a toast says so.
	var before: int = toasts.toast_count()
	press("Ctrl+Shift+T")
	expect(await wait_until(func() -> bool: return toasts.toast_count() > before), "a missing terminal is reported")

	# The fetch read the remote's tags: Push tag only for a tag it lacks.
	_git(repo, ["tag", "smoke-tag", "origin/main"])
	session.refresh()
	expect(await wait_until(func() -> bool: return session.tags().any(
			func(t: Dictionary) -> bool: return String(t["name"]) == "smoke-tag")), "the tag is read")
	expect(session.tag_on_remote("smoke-tag") == "missing",
			"a local tag is not on the remote: %s" % session.tag_on_remote("smoke-tag"))
	page.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool: return page.history().commit_list().row_count() > 0),
			"the history lists commits")
	await get_tree().process_frame
	var tag_ref: Dictionary = {"name": "refs/tags/smoke-tag", "short": "smoke-tag", "kind": "tag", "is_head": false}
	page.history().label_menu_requested.emit(tag_ref, Vector2.ZERO, null)
	expect(&"tag.push" in page.menu_ids(), "its menu offers Push tag: %s" % [page.menu_ids()])
	expect(page.press_menu_id(&"tag.push"), "Push tag runs")
	expect(await wait_until(func() -> bool: return session.tag_on_remote("smoke-tag") == "same"),
			"pushed, the remote has it: %s" % session.tag_on_remote("smoke-tag"))
	page.history().label_menu_requested.emit(tag_ref, Vector2.ZERO, null)
	expect(not &"tag.push" in page.menu_ids(), "a pushed tag offers no push: %s" % [page.menu_ids()])
	page.close_menu()

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## Commit and push: the commit button's ▾ offers it (opening above the
## button), Ctrl+Shift+Enter commits then pushes, and it is greyed while
## amending a pushed commit.
func _commit_push(main: Main, page: RepoTab, session: RepoSession) -> void:
	var repo: String = session.repo_path()
	write_file(repo.path_join("pushed.txt"), "commit and push\n")
	session.refresh()
	page.show_view(WorktreeView.View.CHANGES)
	var box: CommitBox = page.changes().commit_box()
	expect(await wait_until(func() -> bool: return session.change_index("pushed.txt") >= 0), "a new file to commit")
	box.set_message("Commit and push this", "")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"changes.commit_push")),
			"Commit and push is ready: %s" % box.push_block_reason())
	expect(box.more_button().visible and not box.more_button().disabled, "the commit button has its ▾")
	expect_eq(box.more_button().get_parent().get_child_count(), 2,
			"the ▾'s row holds only the button and the ▾ (the undo strip and reason stay under it)")
	box.open_more_menu()
	expect_eq(box.more_menu().labels(), PackedStringArray(["Commit and push"]), "the ▾ offers Commit and push")
	expect(box.more_menu().position.y + box.more_menu().size.y <= int(box.more_button().get_screen_position().y) + 1,
			"its menu opens above the button")
	box.more_menu().hide()
	expect("Commit and push" in main.menu_bar().labels("Commit"), "the Commit menu has it")
	box.focus_summary()
	press("Ctrl+Shift+Enter")
	expect(await wait_until(func() -> bool:
		return _git(repo, ["log", "-1", "--format=%s", "@{upstream}"]) == "Commit and push this"),
			"Ctrl+Shift+Enter committed and pushed: upstream at %s" % _git(repo, ["log", "-1", "--format=%s", "@{upstream}"]))
	expect(await wait_until(func() -> bool: return _ahead(session) == 0 and _behind(session) == 0),
			"nothing left to push: ahead %d" % _ahead(session))

	# Amending the pushed commit would need a force push: greyed, saying why.
	write_file(repo.path_join("pushed.txt"), "amended\n")
	session.refresh()
	expect(await wait_until(func() -> bool: return session.change_index("pushed.txt") >= 0), "an edit to amend with")
	box.begin_amend({"hash": String(session.status().get("oid", "")), "subject": "Commit and push this"})
	expect(await wait_until(func() -> bool: return box.is_amend() and box.can_commit()), "amending the pushed commit")
	expect(not Actions.is_enabled(&"changes.commit_push"), "Commit and push is greyed while amending a pushed commit")
	expect_eq(box.push_block_reason(), "Amending a pushed commit needs a force push", "and says why")
	box.cancel_amend()
	expect(await wait_until(func() -> bool: return not box.is_amend()), "no longer amending")
	_git(repo, ["checkout", "--", "pushed.txt"])
	session.refresh()


## Commits `file` outside the app, then pushes (or publishes) it with Sync.
func _commit_and_push(repo: String, session: RepoSession, button: BigButton, file: String) -> void:
	write_file(repo.path_join(file), "work\n")
	_git(repo, ["add", "--", file])
	_git(repo, ["commit", "--quiet", "-m", "work in %s" % file])
	session.refresh()
	expect(await wait_until(func() -> bool: return _ahead(session) == 1 and button.text in ["Push", "Publish branch"]),
			"the commit is ready to push: %s" % button.text)
	expect(Actions.run_action(&"sync.sync", button), "Sync pushes it")


## Accepts the force push confirmation, which names the rewrite, and waits
## for the push.
func _confirm_force_push(ops: RepoOps, session: RepoSession) -> void:
	var confirm: ConfirmationDialog = ops.confirm_dialog()
	expect(await wait_until(func() -> bool: return confirm.visible), "Force push asks first")
	expect(confirm.dialog_text.begins_with("Replace the old versions of your commits on origin/"),
			"the confirmation names the rewrite: %s" % confirm.dialog_text)
	confirm.get_ok_button().pressed.emit()
	expect(await wait_until(func() -> bool: return _ahead(session) == 0 and _behind(session) == 0),
			"force pushed: ahead %d, behind %d" % [_ahead(session), _behind(session)])
	expect_eq(_git(session.repo_path(), ["rev-parse", "HEAD"]), _git(session.repo_path(), ["rev-parse", "@{upstream}"]),
			"the remote has the rewritten commit")


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


## The local branch the refs mark as checked out, or "".
static func _head_ref(session: RepoSession) -> String:
	for ref: Dictionary in session.branch_refs():
		if bool(ref.get("is_head", false)) and String(ref.get("kind", "")) == "branch":
			return String(ref["short_name"])
	return ""


static func _ahead(session: RepoSession) -> int:
	return int(session.badge().get("ahead", -1))


static func _behind(session: RepoSession) -> int:
	return int(session.badge().get("behind", -1))
