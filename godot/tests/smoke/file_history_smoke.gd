extends SmokeTest
## File history. Opens the history of a renamed file from Changes
## (the uncommitted changes first, then every commit under both names, the
## side branch's among them), checks the bar, the rows' chips and counts, a
## version's details and blame, the rename's old name, the version menu,
## Open, Restore with Undo, two versions into Compare (filtered to the
## file), Open in History, the tab and its ×; the uncommitted row's counts,
## the filter (text, hash, a tag's name, no match, Find), the Compact rows option and the
## switch's Alt+number shortcuts. Then from History's
## file list (a fixed start: "as of …", a deleted file's history, no
## reload), the start chip and its picker (a branch, Current branch, a
## recent commit), from Compare's files, and a commit on another branch shown in
## History (All branches). On fixture `history`: `src/login/auth.rs` was
## `src/auth.rs`, edited on `side` under that name; `gone.txt` was added and
## deleted; `topic` has one more commit; the file is edited locally. It
## restores (then undoes) the file. Then Blame (`_check_blame`).
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILE: String = "src/login/auth.rs"
const OLD: String = "src/auth.rs"
const SUBJECTS: Array[String] = ["Improve login", "Merge side", "Handle empty passwords", "Move auth into login",
	"Check tokens", "Add auth"]

## Lines the fixture's local edit adds and removes.
const WORKING_LINES: Array[int] = [2, 0]

## The subject of the commit each line of the working copy is blamed on
## ("" for the lines not committed yet).
const LINES: Array[String] = ["Add auth", "Add auth", "Move auth into login", "Add auth", "Add auth",
	"Handle empty passwords", "Handle empty passwords", "Handle empty passwords", "Add auth", "Check tokens",
	"Add auth", "Add auth", "Add auth", "Add auth", "Add auth", "Add auth", "Improve login", "Improve login",
	"Improve login", "Improve login", "", ""]

var _opened: PackedStringArray = PackedStringArray()


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("file_history_smoke: no --fixtures, skipped")
		return
	var opener: Callable = RepoOps.opener
	RepoOps.opener = func(opened: String) -> Error:
		_opened.append(opened)
		return OK
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var repo: String = fixtures.path_join("history")
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository opens")
	var worktree: WorktreeView = page.active_view()
	var view: FileView = worktree.file_view()
	var list: FileHistoryList = view.version_list()
	expect(not worktree.file_history_button().visible, "no File history tab without a history")
	expect(Actions.is_enabled(&"view.file_history"), "View → File history opens its empty state")
	expect_eq(ActionRegistry.context_for(&"file_history.restore"), &"File history", "version actions work in the view")
	expect_eq(ActionRegistry.context_for(&"file_history.open"), ActionRegistry.GLOBAL, "opening a history works anywhere")
	expect(ActionRegistry.contexts_overlap(&"Diff", &"File history"), "the diff shows inside File history")
	for action: ActionRegistry.Action in Actions.with_shortcuts():
		if String(action.id).begins_with("file_history.") or action.id == &"view.file_history":
			for text: String in action.default_shortcuts:
				expect(Actions.conflicts(action.id, text).is_empty(), "default %s of %s clashes" % [text, action.id])

	# From Changes: the highlighted file, read from HEAD.
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	expect(await wait_until(func() -> bool: return session.change_count() == 2), "two changed files")
	expect(await _select_change(changes, session, FILE), "the edited file's diff loads")
	changes.list().context_menu_requested.emit(changes.list().cursor, Vector2(10, 10))
	expect(tr("File history") in changes.menu_labels(), "the files' menu offers it: %s" % changes.menu_labels())
	changes.context_menu().hide()
	expect(Actions.run_action(&"file_history.open"), "File history runs")
	expect_eq(page.view, WorktreeView.View.FILE, "the File history view shows")
	expect(worktree.file_history_button().visible and worktree.file_history_button().button_pressed,
			"its tab shows, pressed")
	expect(await _loaded(session, view), "the history loads")
	var info: Dictionary = session.file_history_info()
	expect_eq(int(info["count"]), 6, "six commits changed the file")
	expect(bool(info["has_working"]), "and it has uncommitted changes")
	expect_eq(Array(info["names"] as PackedStringArray), [FILE, OLD], "both names are known")
	expect_eq(view.path_label().path, FILE, "the bar names the file")
	expect(view.path_label().tooltip_text.contains(OLD), "its tooltip has the old name: %s" % view.path_label().tooltip_text)
	expect(view.filter_count_text().is_empty(), "no count without a filter")
	expect_eq(view.start_text(), session.current_branch(), "the start chip names the current branch")
	expect_eq(view.start_chip().theme_type_variation, &"FileHistoryStart", "muted")
	# The chip sits right after the path, not at the bar's end.
	var path_label: PathLabel = view.path_label()
	expect(await wait_until(func() -> bool:
		return absf(path_label.size.x - (path_label.full_width() + 1.0)) <= 2.0),
			"the path takes its own width: %.0f for %.0f" % [path_label.size.x, path_label.full_width()])
	var gap: float = view.start_chip().position.x - (path_label.position.x + path_label.size.x)
	expect(gap >= 0.0 and gap <= 12.0, "the chip follows the path: %.0f px between them" % gap)
	expect_eq(list.row_count(), 7, "the uncommitted changes and six commits")
	expect(list.is_working_row(0), "the uncommitted changes come first")
	for i: int in SUBJECTS.size():
		expect_eq(String(list.version_at(i + 1).get("subject", "")), SUBJECTS[i], "row %d" % (i + 1))

	# The first row is selected: the working copy against HEAD, no details.
	expect(await wait_until(func() -> bool: return list.cursor == 0), "the first row is selected")
	expect(await _version_selected(session, FILE), "the uncommitted changes are selected")
	expect(await wait_until(func() -> bool: return view.blame_view().is_visible_in_tree() and view.blame_view().row_count() > 0),
			"its blame shows, with no switch to turn it off")
	expect(not view.details_header().visible, "no commit details for the uncommitted changes")
	expect(not Actions.is_enabled(&"file_history.restore"), "nothing to restore from your own files")
	expect_eq(Actions.get_action(&"file_history.restore").reason.call(), tr("Already your files"),
			"and it says why")
	# Its row says what the edit is: the lines, counted after the status.
	expect(await wait_until(func() -> bool:
		return int((session.file_history_info()["working"] as Dictionary).get("additions", -1)) >= 0),
			"the uncommitted lines are counted")
	var working: Dictionary = session.file_history_info()["working"]
	expect_eq(String(working["code"]), "M", "the file is modified")
	expect_eq([int(working["additions"]), int(working["deletions"])], WORKING_LINES, "its added and removed lines")
	expect(await wait_until(func() -> bool:
		return list.marks_text(0) == tr("%d lines added, %d removed") % WORKING_LINES),
			"the row's marks say so: %s" % list.marks_text(0))
	expect_eq(String(list.row_data(0).get("subject", "x")), "", "the row has one line, no second text")

	# The third button of the switch is the third view: Alt+3 here.
	expect_eq(Actions.shortcut_label(&"view.file_history"), "Alt+3", "File history is third in the switch")
	expect(worktree.file_history_button().tooltip_text.contains("Alt+3"),
			"its tooltip says so: %s" % worktree.file_history_button().tooltip_text)
	press("Alt+1")
	expect_eq(page.view, WorktreeView.View.CHANGES, "Alt+1 shows Changes")
	press("Alt+3")
	expect_eq(page.view, WorktreeView.View.FILE, "Alt+3 shows the file's history")
	press("Alt+PageUp")
	expect_eq(page.view, WorktreeView.View.HISTORY, "Alt+PageUp goes to the view before")
	press("Alt+PageDown")
	expect_eq(page.view, WorktreeView.View.FILE, "Alt+PageDown comes back")

	# A commit: its details, its counts and its diff of the file.
	list.select_only(1)
	expect(await _version_selected(session, FILE), "Improve login is selected")
	expect(view.details_header().visible, "its details show")
	expect_eq(view.details_header().summary_text(), "Improve login", "with its summary")
	expect(await wait_until(func() -> bool: return view.details_header().has_body()), "and its message once read")
	expect(view.details_header().body_text().contains("Hash passwords"), "the body: %s" % view.details_header().body_text())
	expect_eq(view.details_header().people().size(), 2, "the author and the co-author")
	var improve: Dictionary = list.version_at(1)
	expect_eq(int(improve["additions"]), 4, "four lines added")
	expect_eq(String(improve["code"]), "M", "a modification has no chip")
	expect(list.marks_text(1).contains("4"), "the marks' tooltip counts: %s" % list.marks_text(1))
	await get_tree().process_frame
	expect(list.rows_drawn > 0, "rows are drawn")

	# The rename: its chip, both names, a diff from the old name.
	var rename: int = list.row_of(String(_oid(list, "Move auth into login")))
	expect_eq(rename, 4, "the rename's row")
	list.select_only(rename)
	expect(await _version_selected(session, FILE), "the rename is selected")
	var renamed_version: Dictionary = list.version_at(rename)
	expect_eq(String(renamed_version["code"]), "R", "it is a rename")
	expect_eq(String(renamed_version["original_path"]), OLD, "from the old name")
	expect(list.marks_text(rename).contains(OLD), "the chip's tooltip names it: %s" % list.marks_text(rename))
	expect_eq(view.version_path(), FILE, "Open version takes the new name")
	var side: int = list.row_of(String(_oid(list, "Handle empty passwords")))
	expect_eq(String(list.version_at(side)["path"]), OLD, "the side branch's commit knew the file by its old name")
	var added: Dictionary = list.version_at(list.row_of(String(_oid(list, "Add auth"))))
	expect_eq(String(added["code"]), "A", "the first commit added it")
	expect_eq(int(added["additions"]), 12, "with twelve lines")

	# The filter: only the commits it matches, the uncommitted changes left out.
	var filter: FilterField = view.filter_field()
	press("Ctrl+F")
	expect(filter.text_box().has_focus(), "Find focuses the filter")
	filter.set_text("login")
	expect(await _filtered(session, view, 2), "two commits mention login")
	expect_eq(view.filter_count_text(), "2", "the field counts the matches")
	expect(not list.is_working_row(0), "the uncommitted changes are left out")
	expect_eq([String(list.version_at(0)["subject"]), String(list.version_at(1)["subject"])],
			["Improve login", "Move auth into login"], "the matches, newest first")
	expect_eq(list.cursor, 1, "the selected version stays selected")
	expect(not list.match_strip().visible, "no strip of matches: only they are listed")
	filter.set_text(ShortHash.of(String(added["oid"])))
	expect(await _filtered(session, view, 1), "a hash finds its commit")
	expect_eq(String(list.version_at(0)["subject"]), "Add auth", "the first commit")
	expect(await wait_until(func() -> bool: return list.cursor == 0), "which is selected")
	# A tag's name, any case: the version at it, the details' chip marked.
	OS.execute("git", PackedStringArray(["-C", repo, "tag", "smoke-tag", String(added["oid"])]))
	filter.set_text("SMOKE-TAG")
	expect(await _filtered(session, view, 1), "a tag's name finds its version")
	expect_eq(String(list.version_at(0)["subject"]), "Add auth", "the tagged commit")
	expect(await wait_until(func() -> bool: return view.details_header().ref_chips().any(
			func(chip: RefChip) -> bool: return chip.highlight == "SMOKE-TAG")), "the details mark the tag's chip: %s" % _chips(view.details_header()))
	OS.execute("git", PackedStringArray(["-C", repo, "tag", "-d", "smoke-tag"]))
	filter.set_text("no such words")
	expect(await _filtered(session, view, 0), "nothing matches")
	expect_eq(view.message_text(), tr("No matches"), "it says so: %s" % view.message_text())
	expect_eq(view.filter_count_text(), tr("No matches"), "and the field")
	filter.set_text("")
	expect(await _loaded(session, view), "without the filter every version is back")
	expect_eq(list.row_count(), 7, "the uncommitted changes too")
	expect(view.filter_count_text().is_empty(), "and the count is gone")

	# The bar's options: the rows (History's setting), then the blame's.
	expect(view.filter_field().options_button() == null or not view.filter_field().options_button().visible,
			"the filter has no options button")
	var options: OptionsPopover = view.options_popover()
	view.options_button().pressed.emit()
	expect(options.visible, "the options open")
	expect_eq(options.ids(), PackedStringArray(["rows", "ignore_whitespace", DiffPanel.OPTION_MINIMAP, "follow"]),
			"the rows choice, then the blame's options")
	expect_eq(options.value("rows"), "detailed", "on Detailed")
	(options.control("rows") as SegmentedControl).choice_button("compact").pressed.emit()
	options.hide()
	expect(list.compact and Core.history_compact(), "Compact switches to one-line rows, for History too")
	Actions.run_action(&"history.detailed_rows")
	expect(not list.compact and options.value("rows") == "detailed", "and back, the choice following")
	expect_eq(view.options_badge().count, 0, "the rows are not counted")
	list.select_only(rename)
	expect(await _version_selected(session, FILE), "the rename is selected again")

	# The version menu and Open.
	list.context_menu_requested.emit(rename, Vector2(10, 10))
	expect(view.version_menu().visible, "a version's menu opens")
	for id: StringName in [&"file_history.compare_versions", &"file_history.restore", &"file_history.open_version",
			&"file_history.show_in_history", &"file_history.copy_hash"]:
		expect(id in view.version_menu().action_ids(), "the menu has %s" % id)
	expect(_menu_disabled(view.version_menu(), tr("Compare versions")), "Compare needs two versions")
	view.version_menu().hide()
	var before: int = _opened.size()
	expect(Actions.run_action(&"file_history.open_version"), "Open version runs")
	expect(await wait_until(func() -> bool: return _opened.size() > before), "it opens a file")
	expect(_opened[-1].get_file() == "auth.rs" and not _same(_opened[-1], repo.path_join(FILE)),
			"a copy of that version, not the working file: %s" % _opened[-1])
	expect(await wait_until(func() -> bool: return view.blame_view().row_count() > 0), "the rename's blame shows")
	view.blame_view().context_menu_requested.emit(0, Vector2(10, 10))
	expect(_menu_has(view.blame_menu(), tr("Open")), "the blame's menu has Open")
	view.blame_menu().hide()

	# Restore a version from before the rename into the current name; Undo.
	var path: String = repo.path_join(FILE)
	var edited: String = read_file(path)
	var check: int = list.row_of(String(_oid(list, "Check tokens")))
	list.select_only(check)
	expect(await _version_selected(session, OLD), "Check tokens is selected, under the old name")
	expect(Actions.is_enabled(&"file_history.restore"), "Restore version is offered")
	Actions.run_action(&"file_history.restore")
	expect(await wait_until(func() -> bool:
		var text: String = read_file(path)
		return text != edited and text.contains("check_token") and not text.contains("from_secs(60)")),
			"the file is that version again, under its current name")
	expect(not FileAccess.file_exists(repo.path_join(OLD)), "the old name stays gone")
	expect(await wait_until(func() -> bool: return session.can_undo_discard()), "the restore can be undone")
	session.undo_discard()
	expect(await wait_until(func() -> bool: return read_file(path) == edited), "Undo brings the edit back")
	expect_eq(String(list.version_at(list.cursor).get("subject", "")), "Check tokens", "the selection stays")

	# Two versions open in Compare, the older on the left, filtered to the file.
	list.select_only(1)
	_ctrl_click(list, check)
	expect_eq(list.selected_rows().size(), 2, "Ctrl+click selects a second version")
	expect(Actions.is_enabled(&"file_history.compare_versions"), "Compare versions is offered")
	expect(not Actions.is_enabled(&"file_history.restore"), "Restore needs one version")
	var newer: String = String(list.version_at(1)["oid"])
	var older: String = String(list.version_at(check)["oid"])
	Actions.run_action(&"file_history.compare_versions")
	expect_eq(page.view, WorktreeView.View.COMPARE, "Compare shows")
	var compare: CompareView = worktree.compare()
	expect_eq(String(compare.shown_request().get("left", "")), older, "the older version is on the left")
	expect_eq(String(compare.shown_request().get("right", "")), newer, "the newer on the right")
	expect(await _compared(session), "the two versions compare")
	expect_eq(String(session.compare_info()["mode"]), "exact", "as a full difference")
	expect_eq(compare.filter_field().text(), "\"%s\"" % FILE, "the filter has the file's exact path")
	expect(await wait_until(func() -> bool: return compare.current_file() == FILE), "and the file is selected")
	expect_eq(compare.file_list().row_count(), 1, "alone in the list")
	expect(worktree.file_history_button().visible, "the File history tab stays")
	expect_eq([Actions.shortcut_label(&"view.compare"), Actions.shortcut_label(&"view.file_history")],
			["Alt+3", "Alt+4"], "Compare took the third place, File history the fourth")
	press("Alt+4")
	expect_eq(page.view, WorktreeView.View.FILE, "Alt+4 is the file's history now")
	press("Alt+3")
	expect_eq(page.view, WorktreeView.View.COMPARE, "and Alt+3 the comparison")
	compare.file_list().context_menu_requested.emit(0, Vector2(10, 10))
	expect(_menu_has(compare.file_menu(), tr("File history")), "Compare's file menu offers the history")
	compare.file_menu().hide()
	Actions.run_action(&"compare.close")
	expect_eq(page.view, WorktreeView.View.FILE, "closing Compare returns to the file's history")
	expect_eq(int(session.file_history_info()["count"]), 6, "which is as it was")

	# Open in History.
	list.select_only(check)
	expect(Actions.is_enabled(&"file_history.show_in_history"), "Open in History is offered")
	Actions.run_action(&"file_history.show_in_history")
	expect_eq(page.view, WorktreeView.View.HISTORY, "History shows")
	var history: HistoryView = page.history()
	expect(await wait_until(func() -> bool: return history.selected_commit().get("hash", "") == older),
			"with the commit selected")
	expect(Actions.is_enabled(&"view.file_history"), "View → File history is enabled now")
	Actions.run_action(&"view.file_history")
	expect_eq(page.view, WorktreeView.View.FILE, "View → File history returns to the file's history")

	# The tab's ×: back to the view the history was opened from.
	worktree.file_history_close_button().pressed.emit()
	expect(not view.has_history(), "the × closes the history")
	expect(not worktree.file_history_button().visible, "its tab goes")
	expect_eq(page.view, WorktreeView.View.CHANGES, "back in Changes, where it was opened")
	expect(not bool(session.file_history_info()["open"]), "the session closed it too")

	# From History's file list: read from that commit ("as of …").
	page.show_view(WorktreeView.View.HISTORY)
	var removal: int = -1
	expect(await wait_until(func() -> bool: return history.commit_list().row_count() >= 8), "History lists the commits")
	for row: int in history.commit_list().row_count():
		if String(history.commit_list().row_data(row).get("subject", "")) == "Add a scratch file":
			removal = row
	expect(removal >= 0, "History has the commit that added gone.txt")
	history.commit_list().select_only(removal)
	var details: CommitDetails = history.details()
	expect(await wait_until(func() -> bool: return details.file_list().path_at(details.file_list().cursor) == "gone.txt"),
			"its file is selected")
	details.file_list().context_menu_requested.emit(0, Vector2(10, 10))
	expect(_menu_has(details.file_menu(), tr("File history")), "History's file menu offers the history")
	details.file_menu().hide()
	Actions.run_action(&"file_history.open")
	expect_eq(page.view, WorktreeView.View.FILE, "the File history view shows")
	expect(await _loaded(session, view), "gone.txt's history loads")
	expect_eq(int(session.file_history_info()["count"]), 1, "as of that commit: only its addition")
	expect(not bool(session.file_history_info()["has_working"]), "a fixed start has no uncommitted changes")
	expect(view.start_text().contains("Add a scratch file"), "the bar says where it starts: %s" % view.start_text())
	expect_eq(String(list.version_at(0)["code"]), "A", "the row is the addition")
	Actions.run_action(&"file_history.close")
	expect_eq(page.view, WorktreeView.View.HISTORY, "closing returns to History")

	# A deleted file's history, read from HEAD: the deletion cannot be restored.
	worktree.open_file_history("gone.txt")
	expect(await _loaded(session, view), "gone.txt's history from HEAD loads")
	expect_eq(int(session.file_history_info()["count"]), 2, "its deletion and its addition")
	expect(await wait_until(func() -> bool: return list.cursor == 0), "the deletion is selected")
	expect_eq(String(list.version_at(0)["code"]), "D", "the newest commit deleted it")
	expect(not Actions.is_enabled(&"file_history.restore"), "a deletion has no version to restore")
	expect_eq(Actions.get_action(&"file_history.restore").reason.call(), tr("Deleted in this commit"),
			"and it says why")
	list.select_only(1)
	expect(Actions.is_enabled(&"file_history.restore"), "the addition can be restored")

	# A new history starts without the last one's filter.
	filter.set_text("scratch")
	expect(await _filtered(session, view, 2), "both commits match")

	# A file nobody committed: only its message.
	worktree.open_file_history("no such file.txt")
	expect(await _loaded(session, view), "an unknown file's history loads")
	expect_eq(view.message_text(), tr("No commits for this file"), "it says so: %s" % view.message_text())
	expect_eq(list.row_count(), 0, "no rows")
	expect(filter.text().is_empty(), "and no filter left from the last history")

	# A history read from another branch: its commit shows in History once
	# all branches are listed.
	worktree.open_file_history(FILE, "topic", "topic")
	expect(await _loaded(session, view), "the history as of topic loads")
	expect_eq(int(session.file_history_info()["count"]), 7, "topic's commit and the six")
	expect_eq(view.start_text(), tr("as of %s") % "topic", "the bar names topic")
	expect_eq(view.start_chip().theme_type_variation, &"FileHistoryStartFixed", "in the accent")
	# The chip picks where the history is read from.
	var picker: ComparePicker = view.start_picker()
	view.start_chip().pressed.emit()
	expect(picker.visible, "a click on the chip opens the picker")
	var picks: PackedStringArray = picker.row_labels()
	expect(not picks.is_empty() and picks[0] == tr("Current branch"), "Current branch first: %s" % picks)
	expect(picks.has("side") and picks.has("topic"), "then the branches")
	expect(picker.choose_row("side"), "side is picked")
	expect(await wait_until(func() -> bool: return String(view.shown_request()["start"]) == "side")
			and await _loaded(session, view), "the history as of side loads")
	expect_eq(view.start_text(), tr("as of %s") % "side", "the chip names side")
	expect(Actions.run_action(&"file_history.start"), "Read history from… runs")
	expect(picker.visible, "and opens the picker")
	expect(picker.choose_row(tr("Current branch")), "Current branch is picked")
	expect(await wait_until(func() -> bool: return String(view.shown_request()["start"]).is_empty())
			and await _loaded(session, view), "the history from HEAD loads")
	expect(bool(session.file_history_info()["has_working"]), "with the uncommitted changes")
	expect_eq(view.start_text(), session.current_branch(), "the chip names the branch again")
	expect_eq(view.start_chip().theme_type_variation, &"FileHistoryStart", "muted")
	view.start_chip().pressed.emit()
	picker.set_filter("Move auth")
	picker.choose_selected()
	expect(await wait_until(func() -> bool: return not String(view.shown_request()["start"]).is_empty())
			and await _loaded(session, view), "a recent commit's history loads")
	expect_eq(view.start_text(), tr("as of %s") % "Move auth into login", "named by its subject")
	expect_eq(int(session.file_history_info()["count"]), 3, "as of the move: it and the two before")
	worktree.open_file_history(FILE, "topic", "topic")
	expect(await wait_until(func() -> bool: return String(view.shown_request()["start"]) == "topic")
			and await _loaded(session, view), "topic again")
	expect(await wait_until(func() -> bool: return list.cursor == 0), "topic's commit is selected")
	var topic_oid: String = String(list.version_at(0)["oid"])
	expect_eq(String(list.version_at(0)["subject"]), "Try a longer timeout", "it is topic's commit")
	expect(not bool(session.history_info().get("all_branches", false)), "History lists the current branch")
	Actions.run_action(&"file_history.show_in_history")
	expect_eq(page.view, WorktreeView.View.HISTORY, "History shows")
	expect(await wait_until(func() -> bool: return bool(session.history_info().get("all_branches", false))),
			"it switches to all branches")
	expect(await wait_until(func() -> bool: return history.selected_commit().get("hash", "") == topic_oid),
			"and selects topic's commit")
	history.set_all_branches(false)

	# From Compare's files: read from the right side.
	worktree.open_compare("side", "topic", false)
	expect(await _compared(session), "side ⇄ topic compares")
	expect(await wait_until(func() -> bool: return not compare.current_file().is_empty()), "a file is selected")
	var target: Dictionary = worktree.file_history_target()
	expect_eq(String(target.get("start", "")), topic_oid, "the history would be read from topic's commit")
	expect_eq(String(target.get("start_name", "")), "topic", "called topic")
	Actions.run_action(&"compare.close")
	Actions.run_action(&"file_history.close")

	await _check_blame(page)

	RepoOps.opener = opener
	for index: int in main.tab_bar().tab_count:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## Blame (from the former `blame_smoke`). Blames a file from Changes (the
## working copy: every line's commit, the uncommitted lines as its own, drawn as added and stepped
## through by the next change, the bar's counts), focuses a commit by
## its gutter (details, tinted lines, the marked version, next change), lets
## go of it, blames before a commit (the version under the old name) until
## the commit that added the file, shows a line's changes in History (the
## commit with the file selected), the Blame and File history actions, a
## deleting commit's message, the options (Follow lines included), Skip
## this commit (the blame's and a version's menus, the faded row, the
## options' count and Clear), and the menus that offer Blame.
## Read-only on the files; the options go to the scratch config, skips to
## the fixture's git dir (cleared at the end).
func _check_blame(page: RepoTab) -> void:
	var session: RepoSession = page.session
	var worktree: WorktreeView = page.active_view()
	var view: FileView = worktree.file_view()
	var list: FileHistoryList = view.version_list()
	var blame: BlameView = view.blame_view()
	expect(Actions.get_action(&"file_history.blame") == null, "Blame is File history's: no action of its own")
	expect_eq(ActionRegistry.context_for(&"blame.before"), &"File history", "its actions work in the view")
	expect(not Actions.is_enabled(&"blame.before"), "nothing to blame before without a blame")
	expect_eq(Actions.get_action(&"blame.before").reason.call(), tr("No blame open"), "and it says why")
	Core.set_blame_ignore_whitespace(false)
	Core.set_blame_follow("off")

	# From Changes: the working copy, the caret's line kept.
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	expect(await wait_until(func() -> bool: return session.change_count() == 2), "two changed files")
	expect(await _select_change(changes, session, FILE), "the edited file's diff loads")
	changes.list().context_menu_requested.emit(changes.list().cursor, Vector2(10, 10))
	expect(tr("File history") in changes.menu_labels() and not tr("Blame") in changes.menu_labels(),
			"the files' menu offers File history, not Blame: %s" % changes.menu_labels())
	changes.context_menu().hide()
	expect(Actions.run_action(&"file_history.open"), "File history runs")
	expect_eq(page.view, WorktreeView.View.FILE, "the File history view shows")
	expect(await _blamed(session, view), "the blame loads")
	expect(await wait_until(func() -> bool:
		var history: Dictionary = session.file_history_info()
		return not bool(history.get("loading", true)) and list.row_count() == int(history["count"]) + 1),
			"and the versions")
	expect(list.is_working_row(list.cursor), "the uncommitted changes are selected")
	var info: Dictionary = session.blame_info()
	expect_eq(String(info["oid"]), "", "the working copy is blamed")
	expect_eq(String(info["path"]), FILE, "under its name")
	expect_eq(int(info["lines"]), LINES.size(), "every line of the file")
	expect_eq(int(info["blamed"]), LINES.size(), "each blamed")
	expect_eq(blame.row_count(), LINES.size(), "the view shows them")
	expect(blame.is_visible_in_tree(), "the blame shows")
	expect_eq(view.blame_status_text(), "22 lines · 6 commits", "and counts lines and commits")
	expect(view.blame_message_text().is_empty(), "no message over the lines")
	expect(not view.details_header().visible, "no details without a focused commit")
	var rows: Array = session.blame_lines(0, LINES.size())
	for i: int in LINES.size():
		var row: Dictionary = rows[i]
		expect_eq(String(row.get("summary", "")) if not bool(row["working"]) else "", LINES[i], "line %d" % (i + 1))
		expect_eq(int(row["new"]), i + 1, "line %d's number" % (i + 1))
		expect_eq(bool(row["first"]), i == 0 or LINES[i] != LINES[i - 1], "line %d starts a run" % (i + 1))
	expect(bool(rows[20]["working"]) and is_equal_approx(float(rows[20]["age"]), 1.0), "the uncommitted lines are the newest")
	expect(is_zero_approx(float(rows[0]["age"])), "the first commit's are the oldest")
	expect_eq(String(rows[0]["text"]), "use std::time::Duration;", "the lines have their text")
	expect(not (rows[0]["syntax"] as PackedInt32Array).is_empty(), "and syntax colours")
	expect_eq(blame.gutter_texts(20)[0], tr("Not committed yet"), "the gutter says so")
	expect_eq(blame.gutter_texts(0)[0], "Fixture", "and names the author")
	expect(not blame.gutter_texts(0)[1].is_empty(), "with a date")
	expect(blame.get_tooltip(Vector2(20.0, 5.0)).begins_with("Add auth\nFixture · "),
			"the gutter's tooltip has the subject: %s" % blame.get_tooltip(Vector2(20.0, 5.0)))
	expect(view.left_pane().visible, "the versions stay beside the blame")
	# The working copy's own lines: those not committed yet, drawn as added.
	for i: int in LINES.size():
		expect_eq(bool(rows[i]["own"]), LINES[i].is_empty(), "line %d is the version's own" % (i + 1))
	expect_eq(int(blame.row_data(20)["kind"]), DiffView.KIND_ADDED, "an uncommitted line is drawn as added")
	expect_eq(int(blame.row_data(0)["kind"]), DiffView.KIND_CONTEXT, "a committed one is not")
	expect_eq(session.diff_change_row("blame", false, 0, true), 20, "without a focus, the next change is the version's own")
	expect(not bool(session.blame_info()["focus_lines"]), "nothing focused")

	# A click in the gutter focuses the line's commit.
	var tokens: String = _oid(list, "Check tokens")
	_click_gutter(blame, 9)
	expect(await wait_until(func() -> bool: return view.blame_focus() == tokens), "the clicked line's commit has the focus")
	expect(await wait_until(func() -> bool:
		return view.details_header().visible and view.details_header().commit_oid() == tokens),
			"its details show over the blame")
	expect_eq(list.marked, tokens, "its version is marked in the list")
	expect(list.is_working_row(list.cursor), "the selection stays on the blamed version")
	rows = session.blame_lines(0, LINES.size())
	for i: int in LINES.size():
		expect_eq(bool(rows[i]["focus"]), i == 9, "line %d's focus" % (i + 1))
	expect_eq(session.diff_change_row("blame", false, 0, true), 9, "the next change is the commit's line")
	expect(bool(session.blame_info()["focus_lines"]), "the version has the focused commit's lines")
	expect_eq(view.target_commit(), tokens, "Copy commit hash would copy it")
	expect(Actions.is_enabled(&"file_history.copy_hash") and Actions.is_enabled(&"file_history.show_in_history"),
			"the commit's actions are on")
	blame.context_menu_requested.emit(9, Vector2(40.0, 190.0))
	for id: StringName in [&"blame.before", &"blame.show_changes", &"file_history.show_in_history",
			&"file_history.copy_hash"]:
		expect(id in view.blame_menu().action_ids(), "the blame's menu has %s" % id)
	view.blame_menu().hide()
	_click_gutter(blame, 9)
	expect(await wait_until(func() -> bool: return view.blame_focus().is_empty()), "a second click lets go of it")
	expect(not view.details_header().visible and list.marked.is_empty(), "the details and the mark go")

	# Uncommitted lines have no commit to show; before them is the last commit.
	blame.go_to_line(21)
	expect(not Actions.is_enabled(&"blame.show_changes"), "no changes to show for a line that is not committed")
	expect_eq(Actions.get_action(&"blame.show_changes").reason.call(), tr("Line not committed yet"),
			"it says why")
	expect(view.target_commit().is_empty(), "nor a hash to copy")
	expect(Actions.run_action(&"blame.before"), "Blame before runs on an uncommitted line")
	var newest: String = _oid(list, "Improve login")
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == newest)
			and await _blamed(session, view), "the last commit's version is blamed")
	expect_eq(list.cursor, 1, "and selected")
	expect_eq(int(session.blame_info()["lines"]), 20, "without the uncommitted lines")
	expect_eq(blame.cursor, 19, "the caret stays as near the line as it can")
	# A commit's own lines: those it changed.
	rows = session.blame_lines(0, 20)
	for i: int in 20:
		expect_eq(bool(rows[i]["own"]), LINES[i] == "Improve login", "line %d is the commit's own" % (i + 1))
	expect_eq(session.diff_change_row("blame", false, 0, true), 16, "the next change is the commit's first line")

	# Blame before "Check tokens": the version before it, under the old name.
	# The focused commit has no line there, so the focus goes.
	_click_gutter(blame, 9)
	expect(await wait_until(func() -> bool: return view.blame_focus() == tokens), "the commit is focused again")
	expect(Actions.run_action(&"blame.before"), "Blame before this commit runs")
	var first: String = _oid(list, "Add auth")
	expect(await wait_until(func() -> bool:
		return String(list.version_at(list.cursor).get("oid", "")) == first), "the version before it is selected")
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == first)
			and await _blamed(session, view), "and blamed")
	info = session.blame_info()
	expect_eq(String(info["path"]), OLD, "under the name it had")
	expect_eq(int(info["lines"]), 12, "with the lines it had")
	expect_eq(view.blame_status_text(), "12 lines · 1 commit", "all by one commit")
	expect_eq(blame.cursor, 9, "the caret stays on the line")
	expect(await wait_until(func() -> bool:
		return view.blame_focus().is_empty() and view.details_header().visible and view.details_header().commit_oid() == first),
			"a version without the focused commit's lines lets go of it: the version's details show")
	expect(list.marked.is_empty(), "and of its mark")
	expect(not Actions.is_enabled(&"blame.before"), "the commit that added the file has nothing before it")
	expect_eq(Actions.get_action(&"blame.before").reason.call(), tr("Added in this commit"), "it says why")

	# Show changes: History on the line's commit, with the file (under the
	# name it had there) selected.
	expect(Actions.run_action(&"blame.show_changes"), "Show changes runs")
	expect_eq(page.view, WorktreeView.View.HISTORY, "History shows")
	var history_view: HistoryView = page.history()
	expect(await wait_until(func() -> bool: return history_view.selected_commit().get("hash", "") == first),
			"on the line's commit")
	var details: CommitDetails = history_view.details()
	expect(await wait_until(func() -> bool: return details.file_list().path_at(details.file_list().cursor) == OLD),
			"with the file selected: %s" % details.file_list().path_at(details.file_list().cursor))
	expect(Actions.run_action(&"view.file_history"), "back to the file's history")
	expect(blame.is_visible_in_tree() and String(session.blame_info()["oid"]) == first, "still blaming that version")
	list.select_only(1)
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == newest)
			and await _blamed(session, view), "selecting a version blames it")

	# The options run the blame again and are saved.
	var options: OptionsPopover = view.options_popover()
	view.options_button().pressed.emit()
	expect(options.visible, "the options open")
	expect_eq(options.ids(), PackedStringArray(["rows", "ignore_whitespace", DiffPanel.OPTION_MINIMAP, "follow"]),
			"the rows, then Ignore whitespace, Show minimap and Follow lines")
	expect_eq(String(options.value("follow")), "off", "following nothing")
	expect_eq(view.skipped_text(), tr("None"), "no commits skipped")
	expect_eq((options.control("ignore_whitespace") as ToggleChip).text, tr("Ignore whitespace"), "named")
	expect_eq(view.options_badge().count, 0, "no count while both are off")
	(options.control("ignore_whitespace") as ToggleChip).button_pressed = true
	expect(options.visible, "a chip keeps the popover open")
	options.hide()
	expect(Core.blame_ignore_whitespace(), "Ignore whitespace is saved")
	expect_eq(view.options_badge().count, 1, "the button counts it")
	expect(await _blamed(session, view), "the blame runs again")
	# Show minimap: the diffs' setting, not counted.
	var minimap: ToggleChip = options.control(DiffPanel.OPTION_MINIMAP) as ToggleChip
	expect_eq(minimap.button_pressed, Core.diff_minimap(), "Show minimap as saved")
	var minimap_on: bool = Core.diff_minimap()
	minimap.button_pressed = not minimap_on
	expect_eq(Core.diff_minimap(), not minimap_on, "the chip turns the minimap over")
	expect_eq(view.options_badge().count, 1, "not counted")
	Actions.run_action(&"diff.toggle_minimap")
	expect(Core.diff_minimap() == minimap_on and minimap.button_pressed == minimap_on,
			"the action turns it back, the chip follows")
	Actions.run_action(&"blame.toggle_ignore_whitespace")
	expect(not bool(options.value("ignore_whitespace")) and view.options_badge().count == 0,
			"the action turns it off, the chip and the count follow")
	expect(await _blamed(session, view), "and blames again")
	expect(Actions.run_action(&"blame.toggle_ignore_whitespace"), "Ignore whitespace runs")
	expect(await _blamed(session, view), "the blame runs again")
	Actions.run_action(&"blame.follow_file")
	expect(Core.blame_follow() == "file" and await _blamed(session, view), "Follow lines in the file")
	expect_eq(String(session.blame_info().get("state", "")), "done", "blames")
	(options.control("follow") as SegmentedControl).choice_button("files").pressed.emit()
	expect_eq(Core.blame_follow(), "files", "the segment saves Across files")
	expect(Actions.get_action(&"blame.follow_files").is_checked(), "its action is checked")
	expect_eq(view.options_badge().count, 2, "the button counts both options")
	expect(await _blamed(session, view), "the blame runs again")
	Actions.run_action(&"blame.toggle_ignore_whitespace")
	Actions.run_action(&"blame.follow_off")
	expect(not Core.blame_ignore_whitespace() and Core.blame_follow() == "off", "both off again")
	expect_eq(String(options.value("follow")), "off", "the segment follows")
	expect(await _blamed(session, view), "and blamed again")

	# Skip this commit: the caret's line's commit, in every blame.
	blame.grab_focus()
	blame.go_to_line(9)
	blame.context_menu_requested.emit(9, Vector2(40.0, 190.0))
	expect(_menu_has(view.blame_menu(), tr("Skip this commit")), "the blame's menu offers Skip this commit")
	view.blame_menu().hide()
	expect_eq(view.skip_target(), tokens, "it acts on the caret's line")
	expect(Actions.run_action(&"blame.toggle_skip"), "Skip this commit runs")
	expect(await wait_until(func() -> bool:
		return PackedStringArray(session.blame_info().get("skipped", [])).has(tokens)) and await _blamed(session, view),
			"the commit is skipped and the blame runs again")
	rows = session.blame_lines(0, 20)
	expect(String(rows[9].get("summary", "")) != "Check tokens" or bool(rows[9]["skipped"]),
			"its line goes to an earlier commit, or is marked")
	expect(list.is_skipped(tokens), "its version is faded in the list")
	expect_eq(view.skipped_text(), "1", "the options count it")
	expect_eq(view.options_badge().count, 1, "and the button")
	expect(Actions.is_enabled(&"blame.clear_skips"), "Clear is on")
	# Its version, blamed: still skipped; its menu takes it back.
	var tokens_row: int = list.row_of(tokens)
	list.select_only(tokens_row)
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == tokens)
			and await _blamed(session, view), "a skipped version is blamed")
	expect(PackedStringArray(session.blame_info()["skipped"]).has(tokens), "with its commit still skipped")
	list.grab_focus()
	list.context_menu_requested.emit(tokens_row, Vector2(10, 10))
	expect(_menu_has(view.version_menu(), tr("Don't skip this commit")),
			"the version's menu takes it back: %s" % str(view.version_menu().action_ids()))
	view.version_menu().hide()
	expect(Actions.run_action(&"blame.toggle_skip"), "Don't skip this commit runs")
	expect(await wait_until(func() -> bool:
		var info_now: Dictionary = session.blame_info()
		return PackedStringArray(info_now.get("skipped", [])).is_empty() and String(info_now.get("state", "")) == "done"),
			"nothing is skipped")
	expect(await wait_until(func() -> bool: return not list.is_skipped(tokens)), "the row is not faded")
	# Clear drops the user's skips.
	expect(Actions.run_action(&"blame.toggle_skip"), "skipped again")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"blame.clear_skips")), "Clear is on again")
	expect(Actions.run_action(&"blame.clear_skips"), "Clear runs")
	expect(await wait_until(func() -> bool:
		return PackedStringArray(session.blame_info().get("skipped", [])).is_empty() and view.skipped_text() == tr("None")),
			"nothing is skipped after Clear")
	list.select_only(1)
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == newest)
			and await _blamed(session, view), "back on the newest version")

	expect(view.left_pane().visible, "the versions stay beside the blame")
	expect(blame.gutter_width() > 0.0 and blame.gutter_width() < blame.size.x * 0.5,
			"the gutter leaves room for the lines")

	# File history on the same file leaves the blame as it is.
	expect(Actions.run_action(&"file_history.open"), "File history runs while blaming")
	expect(view.shown_path() == FILE and String(session.blame_info()["oid"]) == newest, "the same history and blame")
	view.version_list().context_menu_requested.emit(view.version_list().cursor, Vector2(10, 10))
	expect(not _menu_has(view.version_menu(), tr("Blame")), "a version's menu has no Blame")
	view.version_menu().hide()

	# A commit that deleted the file has nothing to blame.
	worktree.open_file_history("gone.txt")
	expect(await wait_until(func() -> bool:
		return view.shown_path() == "gone.txt" and list.row_count() == 2 and list.cursor == 0), "a deleted file's history")
	expect(await wait_until(func() -> bool: return view.blame_message_text() == tr("This commit deleted the file.")),
			"the deleting commit says so: %s" % view.blame_message_text())
	expect(not blame.visible, "without lines")
	list.select_only(1)
	expect(await wait_until(func() -> bool: return int(session.blame_info().get("lines", 0)) == 1)
			and await _blamed(session, view), "the commit that added it is blamed")
	expect(view.blame_message_text().is_empty() and blame.visible, "with its line")

	# Closing ends the blame.
	Actions.run_action(&"file_history.close")
	expect(not bool(session.blame_info().get("open", true)), "closing the history closes the blame")


## The blame ended and the view shows all of its lines.
func _blamed(session: RepoSession, view: FileView) -> bool:
	await get_tree().process_frame
	return await wait_until(func() -> bool:
		var info: Dictionary = session.blame_info()
		return bool(info.get("open", false)) and String(info.get("state", "")) == "done" \
				and view.blame_view().visible and view.blame_view().row_count() == int(info["lines"]) \
				and not view.blame_status_text().is_empty() and not view.blame_status_text().begins_with(tr("Blaming")))


func _click_gutter(blame: BlameView, row: int) -> void:
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	click.position = Vector2(20.0, blame.row_top(row) + blame.row_height() * 0.5 - blame.scroll_offset())
	blame._gui_input(click)


## The history ended loading and the view shows it (the view follows the
## session's signal, a frame after the session knows).
func _loaded(session: RepoSession, view: FileView) -> bool:
	await get_tree().process_frame
	return await wait_until(func() -> bool:
		var info: Dictionary = session.file_history_info()
		return bool(info.get("open", false)) and not bool(info.get("loading", true)) \
				and not view.is_loading() \
				and view.version_list().row_count() == int(info["count"]) + (1 if bool(info["has_working"]) else 0))


## The filter's `count` matches are listed (and nothing else).
func _filtered(session: RepoSession, view: FileView, count: int) -> bool:
	await get_tree().process_frame
	return await wait_until(func() -> bool:
		var info: Dictionary = session.file_history_info()
		return not bool(info.get("loading", true)) and not String(info.get("filter", "")).is_empty() \
				and int(info["count"]) == count and view.version_list().row_count() == count)


## Whether the selected version names the file `path` (what Open version
## opens; no diff is loaded for it).
func _version_selected(session: RepoSession, path: String) -> bool:
	return await wait_until(func() -> bool: return session.file_version_path() == path)


func _compared(session: RepoSession) -> bool:
	await get_tree().process_frame
	return await wait_until(func() -> bool:
		var info: Dictionary = session.compare_info()
		return String(info.get("state", "")) == "ready" and not bool(info.get("reloading", false)))


func _select_change(changes: ChangesView, session: RepoSession, path: String) -> bool:
	var index: int = -1
	for row: int in changes.list().row_count():
		if changes.list().path_at(row) == path:
			index = row
	if index < 0:
		return false
	changes.list().select_only(index)
	return await wait_until(func() -> bool:
		var info: Dictionary = session.diff_info()
		return String(info.get("path", "")) == path and String(info.get("state", "")) == "ready")


## The commit whose subject is `subject`, or "".
func _oid(list: FileHistoryList, subject: String) -> String:
	for row: int in list.row_count():
		if String(list.version_at(row).get("subject", "")) == subject:
			return String(list.version_at(row)["oid"])
	return ""


func _ctrl_click(list: FileHistoryList, row: int) -> void:
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	# Ctrl, or Cmd on macOS, matching is_command_or_control_pressed().
	click.command_or_control_autoremap = true
	click.position = Vector2(20.0, list.row_top(row) + list.row_extent(row) * 0.5 - list.scroll_offset())
	list._gui_input(click)


func _same(a: String, b: String) -> bool:
	return a.replace("\\", "/").to_lower() == b.replace("\\", "/").to_lower()


func _menu_has(menu: PopupMenu, label: String) -> bool:
	for i: int in menu.item_count:
		if menu.get_item_text(i) == label:
			return true
	return false


func _menu_disabled(menu: PopupMenu, label: String) -> bool:
	for i: int in menu.item_count:
		if menu.get_item_text(i) == label:
			return menu.is_item_disabled(i)
	return false


## The details' chips as "name~highlight", for failure messages.
func _chips(header: CommitHeader) -> String:
	var out: PackedStringArray = []
	for chip: RefChip in header.ref_chips():
		out.append("%s~%s" % [String(chip.label.get("name", "")), chip.highlight])
	return "[%s] (header highlight %s)" % [", ".join(out), header.highlight]
