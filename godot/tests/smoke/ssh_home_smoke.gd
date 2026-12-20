extends SmokeTest
## Repositories on SSH hosts on Home (docs/SSH.md), through the stand-in
## (`Core.enable_ssh_stand_in`; `Core.restore_settings` puts its hosts back
## up after each test): Add lists Open on SSH host…; the form splits a paste,
## suggests the library's hosts, lists a host's folders, checks a
## repository, shows newkey.standin's key with Trust and passes once
## trusted; a row's host chip and `user@host:/path`; offline.standin's row
## label with Retry; Forward my ssh agent saved for the host.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("ssh_home_smoke: no --fixtures, skipped")
		return
	Core.enable_ssh_stand_in()
	var repo: String = fixtures.path_join("repo-1")
	var on_box: String = "ssh://box.standin" + host_path(repo)
	var offline: String = "ssh://offline.standin" + host_path(repo)
	Core.library_add(on_box)
	Core.library_add(offline)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	while main.tab_count() > 0:
		main.close_tab(0)
	await get_tree().process_frame
	var home: Home = main.home()
	var ops: LibraryOps = main.library_ops()

	home.open_add_menu()
	expect(&"repo.open_ssh" in home.add_menu().action_ids(), "Add lists Open on SSH host…")
	home.add_menu().hide()

	# Rows: the chip, user@host:/path, and the offline host's label and Retry.
	expect(await wait_until(func() -> bool: return home.row_for(on_box) != null), "the SSH rows are listed")
	var row: Control = home.row_for(on_box)
	var chip: HostChip = row.find_child("HostChip", true, false) as HostChip
	expect(chip != null and chip.host_name == "box.standin", "an SSH row shows its host chip")
	expect(await wait_until(func() -> bool:
		return home.row_for(on_box).find_child("Branch", true, false) != null), "the host's row reads its branch")
	expect(home.row_for(on_box).tooltip_text.begins_with("box.standin:" + host_path(repo)),
			"the row names user@host:/path")
	expect(await wait_until(func() -> bool:
		return home.row_for(offline).find_child("Connect", true, false) != null), "an unreachable host's row says so")
	var down: Control = home.row_for(offline)
	expect_eq((down.find_child("Connect", true, false) as Label).text, "Can't reach offline.standin",
			"the row's label names the host")
	expect((down.find_child("HostChip", true, false) as HostChip).dimmed, "its host chip is dimmed")
	expect(_button(down, "Retry") != null, "an unreachable host's row has Retry")

	# The row menu: Forward my ssh agent for SSH rows, no file manager.
	home.show_menu(_library_row(on_box), Vector2(40, 40))
	expect(&"home.row_forward_agent" in home.row_menu().action_ids(), "an SSH row's menu has Forward my ssh agent")
	expect_eq(Actions.disabled_reason(&"home.row_show"), "On an SSH host", "Show in file manager is greyed")
	expect_eq(Actions.disabled_reason(&"home.row_relocate"), "On an SSH host", "Change location… is greyed")
	expect(Actions.run_action(&"home.row_forward_agent") and Core.forward_agent("box.standin"),
			"Forward my ssh agent is saved for the host")
	Core.set_forward_agent("box.standin", false)
	home.row_menu().hide()

	# The form.
	var form: SshOpenForm = ops.ssh_form()
	Actions.run_action(&"repo.open_ssh")
	expect(form.form().visible, "Open on SSH host… opens its form")
	form.type_into("host", "box")
	expect("box.standin" in form.completion().tokens(), "the Host field suggests the library's hosts")
	form.type_into("host", "box.standin:" + host_path(repo))
	expect_eq(form.form().values()["host"], "box.standin", "a pasted location fills the host")
	expect_eq(form.form().values()["path"], host_path(repo), "and the path")
	# Typed past the folder, as other tests add folders beside the fixtures.
	form.type_into("path", host_path(repo.get_base_dir()) + "/repo-")
	form.list_now()
	expect(await wait_until(func() -> bool: return "repo-1" in _texts(form)), "the Path field lists the host's folders")
	form.type_into("path", host_path(repo.get_base_dir()))
	form.check_now()
	expect(await wait_until(func() -> bool: return form.status_text().begins_with("Not a repository")),
			"a folder outside a repository is no repository")
	form.type_into("path", host_path(repo))
	form.check_now()
	expect(await wait_until(func() -> bool: return form.status_text().begins_with("Repository · main")),
			"the check finds the repository and its branch")
	expect(not form.form().get_ok_button().disabled, "Open lights up after the check")
	form.type_into("host", "newkey.standin")
	form.check_now()
	expect(await wait_until(func() -> bool: return form.status_text().begins_with("Unknown host key")),
			"an unknown host key shows")
	expect(form.trust_button().visible and form.form().get_ok_button().disabled, "with Trust, and Open greyed")
	form.trust_button().pressed.emit()
	expect(await wait_until(func() -> bool: return form.status_text().begins_with("Repository")),
			"once trusted, the check passes")
	expect(form.form().submit(), "Open opens it")
	expect(await wait_until(func() -> bool: return main.tab_count() == 1), "the repository opens in a tab")
	expect_eq(main.tab_bar().host_at(main.tab_bar().current_tab), "newkey.standin", "its tab shows the host chip")

	main.queue_free()
	await get_tree().process_frame


## `path` as the stand-in's host sees it: Git Bash's `/c/…` on Windows.
static func host_path(path: String) -> String:
	var slashed: String = path.replace("\\", "/")
	if slashed.length() > 1 and slashed[1] == ":":
		return "/" + slashed[0].to_lower() + slashed.substr(2)
	return slashed


func _library_row(path: String) -> Dictionary:
	for row: Dictionary in Core.library_rows():
		if Paths.same(String(row["path"]), path):
			return row
	return {}


func _button(control: Control, text: String) -> Button:
	for button: Node in control.find_children("*", "Button", true, false):
		if (button as Button).text == text:
			return button as Button
	return null


## The completion list's row texts.
func _texts(form: SshOpenForm) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for entry: Dictionary in form.completion().rows():
		out.append(String(entry.get("text", "")))
	return out
