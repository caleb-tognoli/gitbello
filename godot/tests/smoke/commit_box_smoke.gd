extends SmokeTest
## The commit box's message on a repository built here in the fixtures
## folder: `commit.template` filling an empty box (and an untouched template
## keeping Commit disabled), the unsent message kept across a closed and
## reopened tab, Commit anyway after a rejecting pre-commit hook, and Commit
## unsigned after signing fails (a commit, then one finishing a merge).
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("commit_box_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("commit-box")
	_build_repo(repo, fixtures.path_join("commit-box-template.txt"))

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.change_count() == 1), "the repository loads")
	page.show_view(WorktreeView.View.CHANGES)
	var box: CommitBox = page.changes().commit_box()

	# The template fills the empty box; untouched, it is no message.
	expect(await wait_until(func() -> bool: return box.summary() == "TICKET-"),
			"the template fills the box: %s" % box.summary())
	expect_eq(box.body(), "Why:", "its comment lines are left out")
	expect(box.is_blank(), "an untouched template counts as empty")
	expect(not box.can_commit(), "Commit waits for a summary of the user's")
	expect_eq(box.block_reason(), "Write a summary", "and says so")

	# Typing saves the draft after a pause; a reopened tab brings it back.
	box.focus_summary()
	type_text("12 Fix login")
	await get_tree().process_frame
	var key: String = session.repo_path()
	expect(await wait_until(func() -> bool: return Core.commit_draft(key).size() == 2),
			"the draft is saved after a pause")
	expect_eq(Core.commit_draft(key)[0], "TICKET-12 Fix login", "with the typed summary")
	box.set_message("TICKET-12 Fix login", "Why: the session expired")
	main.close_tab(0)
	await get_tree().process_frame
	expect_eq(Core.commit_draft(key), PackedStringArray(["TICKET-12 Fix login", "Why: the session expired"]),
			"closing the tab saves the draft")
	page = main.open_repo(repo)
	session = page.session
	expect(await wait_until(func() -> bool: return session.change_count() == 1), "the repository reopens")
	page.show_view(WorktreeView.View.CHANGES)
	box = page.changes().commit_box()
	expect_eq(box.summary(), "TICKET-12 Fix login", "the reopened tab has the draft's summary")
	expect_eq(box.body(), "Why: the session expired", "and its body")
	expect(await wait_until(func() -> bool: return box.template()[0] == "TICKET-"), "the template is read again")
	expect_eq(box.summary(), "TICKET-12 Fix login", "a draft wins over the template")

	# A rejecting hook: its output, then Commit anyway without hooks.
	var hook_path: String = repo.path_join(".git/hooks/pre-commit")
	write_file(hook_path, "#!/bin/sh\necho 'lint says no' >&2\nexit 1\n")
	FileAccess.set_unix_permissions(hook_path, FileAccess.UNIX_EXECUTE_OWNER | FileAccess.UNIX_READ_OWNER \
			| FileAccess.UNIX_WRITE_OWNER)
	expect(await wait_until(func() -> bool: return box.can_commit()), "the draft can be committed")
	expect(box.commit(), "the commit starts")
	expect(await wait_until(func() -> bool: return not box.is_busy() and box.output_text().contains("lint says no")),
			"the hook's output shows: %s" % box.output_text())
	expect(box.can_commit_anyway(), "Commit anyway is offered")
	expect_eq(_git(repo, ["log", "-1", "--format=%s"]), "base", "nothing was committed")
	expect(box.commit_anyway(), "Commit anyway starts")
	expect(await wait_until(func() -> bool: return not box.is_busy() \
			and _git(repo, ["log", "-1", "--format=%s"]) == "TICKET-12 Fix login"),
			"it commits past the hook: %s" % box.output_text())
	expect(not box.can_commit_anyway(), "Commit anyway goes with the output")
	expect_eq(box.summary(), "TICKET-", "the template is back after the commit")
	expect_eq(Core.commit_draft(key), PackedStringArray(), "the draft is cleared")

	# A failure that is not a hook's offers nothing, though a hook is installed.
	write_file(repo.path_join("a.txt"), "again\n")
	expect(await wait_until(func() -> bool: return session.change_count() == 1), "a new change arrives")
	box.set_message("Locked out", "")
	write_file(hook_path, "#!/bin/sh\nexit 0\n")
	var lock: String = repo.path_join(".git/refs/heads/main.lock")
	write_file(lock, "")
	expect(box.commit(), "the commit starts")
	expect(await wait_until(func() -> bool: return not box.is_busy() and not box.output_text().is_empty()),
			"git's error shows")
	expect(not box.can_commit_anyway(), "no Commit anyway for git's own error: %s" % box.output_text())
	DirAccess.remove_absolute(lock)
	DirAccess.remove_absolute(hook_path)

	# Signing fails: git's error, then Commit unsigned commits that once. The
	# smoke run's own `commit.gpgsign=false` (GIT_CONFIG_COUNT) is lifted.
	var config_count: String = OS.get_environment("GIT_CONFIG_COUNT")
	OS.set_environment("GIT_CONFIG_COUNT", "0")
	_git(repo, ["config", "gpg.program", fixtures.path_join("no gpg here.exe").replace("\\", "/")])
	_git(repo, ["config", "user.signingkey", "BOGUS0KEY"])
	_git(repo, ["config", "commit.gpgsign", "true"])
	write_file(repo.path_join("a.txt"), "signed?\n")
	expect(await wait_until(func() -> bool: return session.change_count() == 1), "a change to sign")
	box.set_message("Unsigned once", "")
	expect(box.commit(), "the signed commit starts")
	expect(await wait_until(func() -> bool: return not box.is_busy() and box.can_commit_unsigned()),
			"signing fails and Commit unsigned is offered: %s" % box.output_text())
	expect(not box.can_commit_anyway(), "not Commit anyway")
	expect(_git(repo, ["log", "-1", "--format=%s"]) != "Unsigned once", "nothing was committed")
	expect(box.commit_unsigned(), "Commit unsigned starts")
	expect(await wait_until(func() -> bool: return not box.is_busy() \
			and _git(repo, ["log", "-1", "--format=%s"]) == "Unsigned once"),
			"it commits without signing: %s" % box.output_text())
	expect_eq(_git(repo, ["log", "-1", "--format=%G?"]), "N", "unsigned")
	expect(not box.can_commit_unsigned(), "Commit unsigned goes with the output")
	expect_eq(_git(repo, ["config", "commit.gpgsign"]), "true", "signing stays on")

	# Finishing a merge: Commit unsigned makes the merge commit.
	_git(repo, ["branch", "side", "HEAD~1"])
	_git(repo, ["checkout", "-q", "side"])
	write_file(repo.path_join("a.txt"), "side\n")
	_git(repo, ["-c", "commit.gpgsign=false", "commit", "-q", "-am", "side"])
	_git(repo, ["checkout", "-q", "main"])
	_git(repo, ["merge", "side"])
	expect(await wait_until(func() -> bool: return session.commit_mode() == "merge"), "a merge stopped on a conflict")
	write_file(repo.path_join("a.txt"), "merged\n")
	_git(repo, ["add", "a.txt"])
	expect(await wait_until(func() -> bool: return int(session.operation_info().get("conflicts", -1)) == 0 \
			and int(session.operation_info().get("resolved", 0)) == 1 and box.can_commit()),
			"the resolved merge can be committed: %s" % box.block_reason())
	expect(box.commit(), "the merge commit starts")
	expect(await wait_until(func() -> bool: return not box.is_busy() and box.can_commit_unsigned()),
			"signing fails there too: %s" % box.output_text())
	expect(box.commit_unsigned(), "Commit unsigned starts there too: %s" % box.block_reason())
	expect(await wait_until(func() -> bool: return not box.is_busy() \
			and _git(repo, ["log", "-1", "--format=%P"]).split(" ").size() == 2),
			"the merge is committed: %s" % box.output_text())
	expect_eq(_git(repo, ["log", "-1", "--format=%G?"]), "N", "unsigned")
	expect(await wait_until(func() -> bool: return session.commit_mode() != "merge"), "the merge is over")
	_git(repo, ["config", "--unset", "commit.gpgsign"])
	if config_count.is_empty():
		OS.unset_environment("GIT_CONFIG_COUNT")
	else:
		OS.set_environment("GIT_CONFIG_COUNT", config_count)

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _build_repo(repo: String, template: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Smoke"])
	_git(repo, ["config", "user.email", "smoke@example.com"])
	write_file(repo.path_join("a.txt"), "a\n")
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", "base"])
	write_file(template, "# Summary: TICKET-<n> what changed\nTICKET-\n\n# Why it changed\nWhy:\n")
	_git(repo, ["config", "commit.template", template])
	write_file(repo.path_join("a.txt"), "a2\n")


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
