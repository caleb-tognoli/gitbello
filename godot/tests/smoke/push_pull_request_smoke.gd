extends SmokeTest
## Pushing branches by name and Create pull request. `repo-28`'s `origin`
## reads as github.com/me/app and pushes to its local bare remote. In
## `feature/login`'s menu (checked out in the linked worktree, never pushed)
## Publish branch and Create pull request show; the latter
## publishes it and opens the new pull request page (recorded, not opened).
## A commit there lists it in Repository → Push ▸ beside `main`; its row
## pushes it. Sync ▾ has Create pull request, hidden on `main` itself.
## Compare's bar shows Pull request for two branches. In Remotes…, Web pages
## ▸ None hides the item and Automatic brings it back.
## Uses fixture `repo-28`. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("push_pull_request_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-28")
	var worktree: String = fixtures.path_join("repo-28-feature")
	var bare: String = fixtures.path_join("repo-28-origin.git")
	_git(repo, ["remote", "set-url", "origin", "git@github.com:me/app.git"])
	_git(repo, ["config", "remote.origin.pushurl", bare])
	var opened: PackedStringArray = []
	var open_url: Callable = RepoOps.open_url
	RepoOps.open_url = func(url: String) -> void: opened.append(url)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.can_fetch()), "the repository is ready")
	expect(await wait_until(func() -> bool: return String(_origin(session).get("host", "")) == "GitHub"),
			"origin reads as GitHub: %s" % [_origin(session)])
	var login: Dictionary = {"type": "branch", "name": "refs/heads/feature/login", "short": "feature/login",
			"is_head": false}
	expect(&"branch.push" in Menus.ref("branch") and &"branch.create_pr" in Menus.ref("branch"),
			"a branch's menu lists Push and Create pull request")
	expect(&"branch.create_pr" in Menus.ref("remote"), "a remote branch's menu lists Create pull request")
	page.ref_scope(login).call(func() -> bool:
		expect(Actions.is_enabled(&"branch.push"), "Push is enabled on a branch never pushed")
		expect_eq(Actions.get_action(&"branch.push").menu_label, "Publish branch", "it publishes")
		expect(Actions.is_visible(&"branch.create_pr"), "Create pull request shows on a GitHub remote")
		expect_eq(Actions.get_action(&"branch.create_pr").menu_label, "Create pull request",
				"publishing first keeps the plain label")
		expect(Actions.run_action(&"branch.create_pr"), "Create pull request runs")
		return true)
	var toasts: Toasts = main.toasts()
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has("Pushed feature/login")),
			"the toast names the published branch: %s" % [toasts.toast_texts()])
	expect(await wait_until(func() -> bool: return not opened.is_empty()), "the page opens after the push")
	expect_eq(opened, PackedStringArray(["https://github.com/me/app/compare/main...feature/login?expand=1"]),
			"the new pull request page")
	expect_eq(_git(bare, ["rev-parse", "feature/login"]), _git(repo, ["rev-parse", "feature/login"]),
			"the remote has the branch")

	_git(worktree, ["commit", "--quiet", "--allow-empty", "-m", "More on login"])
	session.refresh()
	expect(await wait_until(func() -> bool: return session.push_candidates().size() == 2),
			"main and feature/login are only ahead: %s" % [session.push_candidates()])
	var bar: AppMenuBar = main.menu_bar()
	bar.labels("Repository")
	expect_eq(bar.menu("Repository").submenu("Push").labels(),
			PackedStringArray(["All 2 branches", "feature/login  1", "main  1"]),
			"Repository → Push ▸: All first, then a row per branch")
	expect(bar.press("Repository", "feature/login  1"), "a branch's row runs")
	expect(await wait_until(func() -> bool: return session.push_candidates().size() == 1),
			"feature/login was pushed: %s" % [session.push_candidates()])

	expect(&"sync.create_pr" in WorktreeView.SYNC_MENU, "Sync ▾ lists Create pull request")
	expect(not Actions.is_visible(&"sync.create_pr"), "hidden on main, the default branch itself")

	var view: WorktreeView = main.current_view()
	view.open_compare("main", "feature/login", false)
	var pr_button: BaseButton = view.compare().bar_button("pull_request")
	expect(await wait_until(func() -> bool: return pr_button.visible), "Compare's bar shows Pull request")
	expect_eq((pr_button as Button).text, "Pull request", "named after GitHub's word")

	var origin: Dictionary = {"type": "remote_repo", "name": "origin", "short": "origin"}
	var web_pages: Dictionary = Menus.web_pages()
	expect(not web_pages.is_empty(), "Remotes… has Web pages ▸")
	page.ref_scope(origin).call(func() -> bool:
		expect(Actions.get_action(&"remote.web_host_auto").is_checked(), "Automatic is checked")
		expect(Actions.run_action(&"remote.web_host_none"), "Web pages ▸ None runs")
		return true)
	expect(await wait_until(func() -> bool: return String(_origin(session).get("web_host", "")) == "none"),
			"origin's web pages are off: %s" % [_origin(session)])
	page.ref_scope(login).call(func() -> bool:
		expect(not Actions.is_visible(&"branch.create_pr"), "no Create pull request without web pages")
		return true)
	page.ref_scope(origin).call(func() -> bool:
		expect(Actions.run_action(&"remote.web_host_auto"), "Web pages ▸ Automatic runs")
		return true)
	expect(await wait_until(func() -> bool: return String(_origin(session).get("web_host", "x")).is_empty()),
			"origin's name decides again")

	RepoOps.open_url = open_url
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


static func _origin(session: RepoSession) -> Dictionary:
	for remote: Dictionary in session.remote_list():
		if String(remote["name"]) == "origin":
			return remote
	return {}


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
