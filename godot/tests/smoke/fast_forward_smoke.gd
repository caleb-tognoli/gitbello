extends SmokeTest
## Repository → Fast-forward ▸. After a fetch, `repo-24`'s `main` has
## diverged (not a candidate): the submenu is greyed and says why. The test
## then makes `feature/login` (checked out in the linked worktree) and a new
## `release` (checked out nowhere) track `origin/main` while only behind it.
## The submenu lists All 2 branches, then a row per branch (Sync ▾ leaves it
## out); All moves both (the worktree's files too), the toast names them, and
## its Undo puts them back; a branch's row moves only that branch.
## Uses fixture `repo-24`. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("fast_forward_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-24")
	var worktree: String = fixtures.path_join("repo-24-feature")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.can_fetch()), "the repository is ready")
	var action: ActionRegistry.Action = Actions.get_action(&"sync.fast_forward_branches")
	expect(action != null, "Fast-forward branches is registered")
	expect(not (&"sync.fast_forward_branches" in WorktreeView.SYNC_MENU), "Sync ▾ leaves it out")
	var bar: AppMenuBar = main.menu_bar()

	expect(Actions.run_action(&"sync.fetch"), "fetch runs")
	expect(await wait_until(func() -> bool: return int(session.badge().get("behind", 0)) == 1),
			"the fetch found main one behind")
	expect(not action.is_enabled(), "a diverged main is not fast-forwarded")
	expect_eq(Actions.disabled_reason(&"sync.fast_forward_branches"), "No branch is only behind its upstream",
			"it says why it is greyed")
	expect("Fast-forward (disabled)" in bar.labels("Repository"),
			"Repository lists Fast-forward ▸, greyed: %s" % [bar.labels("Repository")])
	expect_eq(_tooltip(bar.menu("Repository"), "Fast-forward"), "No branch is only behind its upstream",
			"the greyed submenu says why")

	var before: String = _git(repo, ["rev-parse", "origin/main~1"])
	_git(repo, ["branch", "--quiet", "release", "origin/main~1"])
	_git(repo, ["branch", "--quiet", "-u", "origin/main", "release"])
	_git(repo, ["branch", "--quiet", "-u", "origin/main", "feature/login"])
	session.refresh()
	expect(await wait_until(func() -> bool: return session.fast_forward_candidates().size() == 2),
			"two branches are only behind: %s" % [session.fast_forward_candidates()])
	expect(action.is_enabled(), "the action is enabled")
	expect_eq(action.menu_label, "Fast-forward 2 branches", "the menu label counts them")
	expect_eq(String(session.fast_forward_candidates()[0]["branch"]), "feature/login", "A–Z")

	var toasts: Toasts = main.toasts()
	bar.labels("Repository")
	var rows: PackedStringArray = bar.menu("Repository").submenu("Fast-forward").labels()
	expect_eq(rows, PackedStringArray(["All 2 branches", "feature/login  1", "release  1"]),
			"All first, then a row per branch with how far behind")
	expect(bar.menu("Repository").submenu("Fast-forward").get_item_icon(2) != null, "behind the pull icon")
	expect(bar.press("Repository", "All 2 branches"), "Repository → Fast-forward ▸ All 2 branches runs")
	var done: String = "Fast-forwarded feature/login, release"
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has(done)),
			"the toast names what moved: %s" % [toasts.toast_texts()])
	var upstream: String = _git(repo, ["rev-parse", "origin/main"])
	expect_eq(_git(repo, ["rev-parse", "release"]), upstream, "release moved")
	expect_eq(_git(repo, ["rev-parse", "feature/login"]), upstream, "feature/login moved")
	expect(FileAccess.file_exists(worktree.path_join("remote.txt")), "the worktree's files followed")
	expect(await wait_until(func() -> bool: return session.fast_forward_candidates().is_empty()),
			"nothing is left behind")
	expect_eq(action.menu_label, "Fast-forward branches", "the label without candidates")

	expect(toasts.press_fix("Undo"), "the toast offers Undo")
	expect(await wait_until(func() -> bool: return _git(repo, ["rev-parse", "release"]) == before \
			and _git(repo, ["rev-parse", "feature/login"]) == before),
			"Undo puts both back")
	expect(await wait_until(func() -> bool: return not FileAccess.file_exists(worktree.path_join("remote.txt"))),
			"the worktree's files went back")
	expect(await wait_until(func() -> bool: return session.fast_forward_candidates().size() == 2),
			"both are behind again")

	expect(bar.press("Repository", "release  1"), "a branch's row runs")
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has("Fast-forwarded release")),
			"the toast names only that branch: %s" % [toasts.toast_texts()])
	expect_eq(_git(repo, ["rev-parse", "release"]), upstream, "release moved")
	expect_eq(_git(repo, ["rev-parse", "feature/login"]), before, "feature/login stayed")
	expect(await wait_until(func() -> bool: return session.fast_forward_candidates().size() == 1),
			"one is left behind")
	bar.labels("Repository")
	expect_eq(bar.menu("Repository").submenu("Fast-forward").labels(), PackedStringArray(["feature/login  1"]),
			"with one left, no All row")
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## The tooltip of the item labelled `text` in `menu`.
static func _tooltip(menu: ActionMenu, text: String) -> String:
	for i: int in menu.item_count:
		if menu.get_item_text(i) == text:
			return menu.get_item_tooltip(i)
	return ""


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
