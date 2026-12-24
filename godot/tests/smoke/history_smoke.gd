extends SmokeTest
## Selecting a commit in the history shows its details, files and the
## first file's diff; Right and Left move between list, files and diff. The
## files sit beside the diff and the details' sizes are saved. First the
## two-line rows (from the former `history_rows_smoke`): initials, dates,
## the author line, ref chips, the details' people and refs, Compact rows
## and Show graph. The layout picker is `diff_modes_smoke`'s.
## Parent navigation merges the fixture's local remote into `repo-5`.
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const DAY: int = 86400


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("history_smoke: no --fixtures, skipped")
		return
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(fixtures.path_join("repo-5"))
	var history: HistoryView = page.history()
	var list: CommitList = history.commit_list()
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "three commits")
	await _check_rows(main, page, fixtures)
	var details: CommitDetails = history.details()
	expect(await wait_until(func() -> bool: return list.cursor == 0),
			"the newest commit is selected by default: %d" % list.cursor)
	expect(await wait_until(func() -> bool: return details.summary_text() == "Improve app"),
			"details show the newest commit: %s" % details.summary_text())
	list.grab_focus()
	var diff: DiffView = details.diff_panel().view()
	expect(await wait_until(_diff_has.bind(diff, "v2")), "first file's diff is shown")
	expect_eq(history.status_text(), "", "the search field counts nothing without a search")
	expect(history.find_child("ListHeader", true, false) == null, "there is no header row above the list")
	expect_eq(history.empty_text(), "", "a loaded history has no empty text")
	expect_eq(details.files_header().text(), "1 changed file", "the files header counts the files")
	expect_eq(ListHeader.count_text(12345, "commit"), "12,345 commits", "counts have thousands separators")
	expect_eq(ListHeader.number_text(1234567), "1,234,567", "numbers have thousands separators")
	var first_code: String = String(details.file_list().row(0).get("code", ""))
	expect(not first_code.is_empty(), "the first file has a status code")
	expect_eq(details.diff_panel().status_code(), first_code, "the diff header shows the file's status icon")
	expect_eq(details.diff_panel().path_text(), details.file_list().path_at(0), "the header shows the path")
	expect_eq(FileRowPainter.path_lead("src/ui/a.rs", ""), PackedStringArray(["src/ui", "/"]), "the folder leads the name")
	expect_eq(FileRowPainter.path_lead("a.rs", ""), PackedStringArray(["", ""]), "a top-level file has no folder")
	expect_eq(FileRowPainter.path_lead("docs/b.md", "docs/a.md"), PackedStringArray(["docs/a.md", " → "]), "a rename")
	expect_eq(FileRowPainter.path_lead("lib/u.rs", "src/u.rs"), PackedStringArray(["lib", "/"]), "a move shows its new path")
	expect_eq(FileRowPainter.path_lead("lib/b.rs", "src/a.rs"), PackedStringArray(["lib", "/"]),
			"a move and rename shows its new path")
	expect_eq(FileRowPainter.rename_tip({"path": "lib/u.rs", "original_path": "src/u.rs", "code": "R", "similarity": 92}),
			"Renamed from src/u.rs · 92% similar", "a moved row's tooltip says where it came from")
	var chars: Callable = func(text: String) -> float: return float(text.length())
	expect_eq(FileRowPainter.header_path("lib/core/u.rs", "src/u.rs", 100.0, chars),
			PackedStringArray(["src/u.rs → lib/core/", "u.rs"]), "the header shows both paths")
	expect_eq(FileRowPainter.header_path("lib/core/u.rs", "src/old/u.rs", 22.0, chars),
			PackedStringArray(["…/u.rs → lib/core/", "u.rs"]), "a narrow header cuts the old folders first")
	expect_eq(FileRowPainter.header_path("lib/core/u.rs", "src/old/u.rs", 17.0, chars),
			PackedStringArray(["…/u.rs → …re/", "u.rs"]), "then the new folders, never the new name")
	expect_eq(FileRowPainter.header_path("lib/core/u.rs", "src/old/u.rs", 14.0, chars),
			PackedStringArray(["…/u.rs → ", "u.rs"]), "then the new folders go")
	expect_eq(FileRowPainter.header_path("lib/core/u.rs", "src/old/u.rs", 10.0, chars),
			PackedStringArray(["… → ", "u.rs"]), "then the old name")
	expect_eq(FileRowPainter.header_path("lib/core/u.rs", "src/old/u.rs", 5.0, chars),
			PackedStringArray(["", "u.rs"]), "and at last only the new name is left")
	expect_eq(FileRowPainter.header_path("src/ui/a.rs", "", 8.0, chars), PackedStringArray(["…ui/", "a.rs"]),
			"an unrenamed path cuts its folder from the left")
	expect(details.body_text().is_empty(), "a one-line message has no body")
	expect(details.collapsed, "without a body the details shrink to fit")
	expect(details.totals_text().begins_with("+"), "the files section shows the commit's totals: %s" % details.totals_text())
	expect(details.diff_panel().counts_text().begins_with("+"),
			"the diff header shows the file's counts: %s" % details.diff_panel().counts_text())
	await get_tree().process_frame
	var files_rect: Rect2 = details.file_list().get_global_rect()
	var diff_rect: Rect2 = diff.get_global_rect()
	expect(files_rect.end.x <= diff_rect.position.x and files_rect.position.y < diff_rect.end.y,
			"the files are beside the diff: %s %s" % [files_rect, diff_rect])

	# The details' height and the files' width are saved once for the app.
	details.split_offset = 240
	details.drag_ended.emit()
	details.files_split().split_offset = 260
	details.files_split().drag_ended.emit()
	var saved: Dictionary = Core.repo_ui_state(WorktreeView.PANES_KEY)
	expect_eq(int(saved.get("details_height", 0)), 240, "the details height is saved")
	expect_eq(int(saved.get("details_files_width", 0)), 260, "the files width is saved")

	press("Down")
	expect(await wait_until(func() -> bool: return details.summary_text() == "Add app"),
			"Down shows the next commit: %s" % details.summary_text())

	press("Right")
	expect(details.file_list().has_focus(), "Right moves into the files")
	expect(await wait_until(func() -> bool: return diff.row_count() > 0), "its diff loads")
	press("Right")
	expect(diff.has_focus(), "Right again moves into the diff")
	press("Left")
	expect(details.file_list().has_focus(), "Left goes back to the files")
	press("Left")
	expect(list.has_focus(), "Left again goes back to the commits")

	await _check_search(page.session, list)
	await _check_search_ui(history, list, details)
	await _check_parents(page)
	await _check_merge_parents(page)
	await _check_parent_links(main, page)
	await _check_pending_parents(page)

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## Settings → Interface → Graph lanes reaches the graph, which folds the
## lanes past it into one overflow lane with a tooltip counting them.
func _check_graph_lanes(main: Main, list: CommitList) -> void:
	expect_eq(list._graph.max_lanes, 12, "the graph draws 12 lanes by default")
	expect(Actions.run_action(&"app.settings"), "Settings opens")
	var settings: SettingsWindow = main.settings_window()
	settings.show_category("Interface")
	(settings.get_control(&"graph_lanes") as SpinBox).value = 2
	expect_eq(int(Core.settings()["graph_lanes"]), 2, "Graph lanes saves")
	expect_eq(list._graph.max_lanes, 2, "and reaches the graph")
	# Four lanes passing through, the commit on the fourth: two fold.
	var segments: PackedInt32Array = PackedInt32Array()
	for lane: int in 4:
		segments.append_array([GraphView.SegmentKind.PASS, lane, lane, lane])
	var geometry: GraphView.RowGeometry = list._graph.build({"segments": segments, "column": 3, "color": 3}, 40.0)
	var span: Vector2 = list._graph.overflow_span()
	expect_eq(geometry.folded, 2, "two lanes fold")
	expect(geometry.hollow and is_equal_approx(geometry.node.x, (span.x + span.y) / 2.0),
			"the commit is a hollow dot on the overflow lane")
	expect_eq(geometry.points.size(), 4, "the two lanes under the cap draw solid")
	expect_eq(geometry.gap_points.size(), 2, "the folded lanes draw once, on the overflow lane")
	expect_eq(list._graph.width_for(4), span.y, "the graph is the cap plus the overflow lane wide")
	list._geometry[0] = geometry
	list.set_scroll_offset(0.0)
	var at: Vector2 = Vector2((span.x + span.y) / 2.0, list.row_height() / 2.0)
	expect_eq(list._get_tooltip(at), "2 lanes folded", "the overflow lane's tooltip counts them")
	settings.get_revert_button(&"graph_lanes").pressed.emit()
	expect_eq(list._graph.max_lanes, 12, "revert brings 12 lanes back")
	settings.hide()


## The two-line rows (initials, dates, the author line, ref chips, the
## details' people and refs), then Compact rows and Show graph, on the
## History of `repo-5` before anything changes it.
func _check_rows(main: Main, page: RepoTab, fixtures: String) -> void:
	_check_initials()
	_check_dates()
	_check_summary()
	var was_compact: bool = Core.history_compact()
	if was_compact:
		Core.set_history_compact(false)
	page.show_view(WorktreeView.View.HISTORY)
	var history: HistoryView = page.history()
	var list: CommitList = history.commit_list()
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "three commits")
	expect(not list.compact, "rows have two lines by default")
	var tall: float = list.row_height()
	expect_eq(tall, float(list.get_theme_constant(&"two_line_row_height", CommitList.LIST_THEME_TYPE)),
			"two-line rows use their own height")

	var row: Dictionary = list.row_data(0)
	var meta: String = list.meta_text(row)
	expect(meta.begins_with(String(row["author"]) + " · "), "the author line starts with the author: %s" % meta)
	var paired: Dictionary = row.duplicate()
	paired["coauthors"] = [{"name": "Grace Hopper", "email": "grace@navy.mil"}, {"name": "", "email": "bot@x.org"}]
	expect(list.meta_text(paired).begins_with(String(row["author"]) + " +2 · "),
			"co-authors are counted: %s" % list.meta_text(paired))
	var tooltip: String = list.people_text(paired)
	expect(tooltip.contains("Co-author: Grace Hopper <grace@navy.mil>") and tooltip.contains("<bot@x.org>"),
			"the tooltip lists the co-authors: %s" % tooltip)
	expect(tooltip.ends_with(list.date_text(int(row["time"]))), "the tooltip ends with the exact time")

	await _check_chips(list, history, page)
	await _check_details(list, history, page)

	# Rows (Compact | Detailed) in the search field's options, with the palette's actions.
	var options: OptionsPopover = history.options_popover()
	var rows: SegmentedControl = options.control("rows") as SegmentedControl
	expect(rows != null, "the options have the rows choice")
	expect_eq(options.value("rows"), "detailed", "it shows Detailed for two-line rows")
	expect_eq(rows.choice_button("compact").icon, AppTheme.tintable_icon(&"RowsOneLine"), "Compact has the one-line icon")
	expect(rows.choice_button("detailed").tooltip_text.begins_with("Detailed rows"), "the tooltip names the rows")
	expect(not Actions.get_action(&"history.compact_rows").hidden and not Actions.get_action(&"history.detailed_rows").hidden,
			"Compact rows and Detailed rows are actions")
	history.scope_button().pressed.emit()
	rows.choice_button("compact").pressed.emit()
	expect(options.visible, "the popover stays open")
	options.hide()
	expect(list.compact and Core.history_compact(), "Compact switches and saves")
	expect_eq(options.value("rows"), "compact", "the choice follows")
	expect(not history.scope_button().button_pressed, "compact rows do not light the options button")
	expect_eq(history.search_field().options_badge().count, 0, "and are not counted as a filter")
	# Show graph, beside it: off moves the text to the left edge, saved.
	var graph: ToggleChip = options.control("graph") as ToggleChip
	expect(graph.button_pressed, "Show graph is on by default")
	var with_graph: float = list.text_left()
	history.scope_button().pressed.emit()
	graph.button_pressed = false
	options.hide()
	expect(not list.show_graph and not Core.history_graph(), "Show graph off hides the graph and saves")
	expect(list.text_left() < with_graph, "the text starts further left (%s < %s)" % [list.text_left(), with_graph])
	Actions.run_action(&"history.toggle_graph")
	expect(list.show_graph and Core.history_graph(), "the action brings the graph back")
	expect(bool(options.value("graph")), "and the chip follows")
	_check_graph_lanes(main, list)
	expect(list.row_height() < tall, "compact rows are shorter")
	# Compact rows: the ref icons and the author's avatar on the right.
	await get_tree().process_frame
	await get_tree().process_frame
	var compact_hits: Array = list.chip_rects(0)
	expect(not compact_hits.is_empty() and (compact_hits[0][1] as Dictionary).has("labels"),
			"compact rows draw icon chips: %s" % [compact_hits])
	if not compact_hits.is_empty():
		var icons: Rect2 = compact_hits[compact_hits.size() - 1][0]
		expect(icons.end.x > list.size.x * 0.5, "on the right")
		var avatar_at: Vector2 = Vector2(icons.end.x + list.get_theme_constant(&"avatar_gap", CommitList.LIST_THEME_TYPE)
				+ 2.0, icons.get_center().y)
		expect(list.get_tooltip(avatar_at).begins_with(String(row["author"])),
				"the avatar after them names the author: %s" % list.get_tooltip(avatar_at))
	var other: RepoTab = main.open_repo(fixtures.path_join("repo-1"))
	other.show_view(WorktreeView.View.HISTORY)
	expect(other.history().commit_list().compact, "a new tab opens compact")
	Actions.run_action(&"history.detailed_rows")
	expect(not list.compact and not other.history().commit_list().compact,
			"Detailed rows switches every History view back")
	expect_eq(options.value("rows"), "detailed", "and the choice follows")
	Actions.run_action(&"history.toggle_compact")
	expect(list.compact, "the toggle still flips the rows")
	Actions.run_action(&"history.toggle_compact")
	expect(not Core.history_compact(), "and saves it")

	if was_compact:
		Core.set_history_compact(true)
	main.close_tab(main.tab_count() - 1)
	page.show_view(WorktreeView.View.HISTORY)


func _check_initials() -> void:
	expect_eq(AvatarPainter.initials("Ada Lovelace", "ada@example.com"), "AL", "first and last names")
	expect_eq(AvatarPainter.initials("Jérôme Le Gall", ""), "JG", "accents and middle names")
	expect_eq(AvatarPainter.initials("  caleb ", ""), "C", "a single name")
	expect_eq(AvatarPainter.initials("", "bot@example.com"), "B", "the email without a name")
	expect_eq(AvatarPainter.initials("(bot)", ""), "B", "punctuation is skipped")
	expect_eq(AvatarPainter.initials("", ""), "?", "nothing to go on")
	var a: int = AvatarPainter.color_index("Ada", "Ada@Example.com", 10)
	expect_eq(a, AvatarPainter.color_index("Someone", " ada@example.com", 10), "the colour follows the email")
	expect(a >= 0 and a < 10, "the index is in the palette")


func _check_dates() -> void:
	var now: int = Time.get_unix_time_from_datetime_string("2026-11-07T12:00:00")
	expect_eq(RelativeDate.text(now - 20, now, 0), "just now", "seconds")
	expect_eq(RelativeDate.text(now - 600, now, 0), "10 min ago", "minutes")
	expect_eq(RelativeDate.text(now - 3 * 3600, now, 0), "3 h ago", "hours")
	expect_eq(RelativeDate.text(now - DAY - 60, now, 0), "yesterday", "a day")
	expect_eq(RelativeDate.text(now - 12 * DAY, now, 0), "12 days ago", "days")
	expect_eq(RelativeDate.text(now - 40 * DAY, now, 0), "Sep 28", "a date this year")
	expect_eq(RelativeDate.text(now - 400 * DAY, now, 0), "2025-10-03", "an older date")
	expect_eq(RelativeDate.text(now + 3600, now, 0), "Nov 7", "a future date is shown as a date")
	expect_eq(RelativeDate.exact(now, 3600), "2026-11-07 13:00", "the exact time in local time")


const MAIN_LABEL: Dictionary = {"name": "main", "kind": "branch", "is_head": true, "remote": "",
	"remotes": ["origin/main"]}
const TOPIC: Dictionary = {"name": "topic", "kind": "branch", "is_head": false, "remote": "", "remotes": []}
const ONLY_REMOTE: Dictionary = {"name": "origin/fix", "kind": "remote", "is_head": false,
	"remote": "origin", "remotes": []}
const TAG: Dictionary = {"name": "v1.0", "kind": "tag", "is_head": false, "remote": "", "remotes": []}
const TAG_2: Dictionary = {"name": "v1.0.1", "kind": "tag", "is_head": false, "remote": "", "remotes": []}


func _check_summary() -> void:
	var items: Array[Dictionary] = RefChip.summarize([MAIN_LABEL, TOPIC, ONLY_REMOTE, TAG, TAG_2])
	expect_eq(items.size(), 3, "the current branch, a branch count, a tag count")
	expect_eq(items[0].get("label"), MAIN_LABEL, "the current branch keeps its name")
	expect_eq(items[1].get("labels"), [TOPIC, ONLY_REMOTE], "the other branches are counted")
	expect_eq(items[2].get("labels"), [TAG, TAG_2], "and so are the tags")
	var others: Array[Dictionary] = RefChip.summarize([TOPIC, ONLY_REMOTE, TAG])
	expect(others.size() == 2 and (others[0]["labels"] as Array).size() == 2 and others[1].get("label") == TAG,
			"without the current branch every branch is counted; a lone tag keeps its name: %s" % [others])
	var pair: Array[Dictionary] = RefChip.summarize([MAIN_LABEL, TOPIC])
	expect(pair.size() == 2 and pair[1].get("label") == TOPIC, "one other branch keeps its name: %s" % [pair])
	expect(RefChip.summarize([]).is_empty(), "no refs, no chips")
	var kinds: Array[Dictionary] = RefChip.group_kinds([MAIN_LABEL, TOPIC, ONLY_REMOTE, TAG])
	expect(kinds.size() == 2 and (kinds[0]["labels"] as Array).size() == 3 and (kinds[1]["labels"] as Array).size() == 1,
			"compact rows group the refs by kind")
	expect(RefChip.group_tooltip([TOPIC, ONLY_REMOTE]) == "topic\norigin/fix","an icon's tooltip names its refs")
	expect_eq(RefChip.icon_name(MAIN_LABEL), &"GitRemote", "the cloud replaces the branch icon when merged")
	expect_eq(RefChip.icon_name(TOPIC), &"GitBranch", "a local-only branch has the branch icon")
	expect_eq(RefChip.icon_name(ONLY_REMOTE), &"GitRemote", "a remote branch has the cloud")
	expect_eq(RefChip.icon_name(TAG), &"GitTag", "a tag has the tag icon")
	expect_eq(RefChip.ref_target(ONLY_REMOTE)["name"], "refs/remotes/origin/fix", "menus get the full ref name")
	expect_eq(RefChip.ref_target(TAG)["short"], "v1.0", "and the short one")


func _check_chips(list: CommitList, history: HistoryView, page: RepoTab) -> void:
	var probe: Control = Control.new()
	add_child(probe)
	expect(RefChip.tooltip(MAIN_LABEL).contains("origin/main"), "the merged chip names its remote branch")
	expect(RefChip.shape_icons(probe, [TOPIC]).text == null, "one ref: just the icon")
	var counted: RefChip.Shaped = RefChip.shape_icons(probe, [TOPIC, ONLY_REMOTE, MAIN_LABEL])
	expect(counted.text != null and counted.text.get_size().x > 0.0, "several: the icon and their count")
	expect_eq(counted.icon, &"GitBranch", "several branches: the branch icon")
	expect_eq(RefChip.shape_icons(probe, [ONLY_REMOTE, MAIN_LABEL]).icon, &"GitBranch", "not the first one's cloud")
	expect_eq(RefChip.shape_icons(probe, [TAG, TAG_2]).icon, &"GitTag", "several tags: the tag icon")
	expect_eq(RefChip.shape_icons(probe, [ONLY_REMOTE]).icon, &"GitRemote", "one ref: its own icon")
	var remote_chip: RefChip.Shaped = RefChip.shape(probe, ONLY_REMOTE)
	expect(remote_chip.prefix != null, "a remote branch's prefix is shaped apart")
	var long: Dictionary = TOPIC.duplicate()
	long["name"] = "feature/" + "very-long-branch-name-".repeat(6)
	expect(RefChip.shape(probe, long).size.x <= float(probe.get_theme_constant(&"max_width", RefChip.THEME_TYPE)) + 0.5,
			"a long name is cut to the chip's width")
	expect(RefChip.names_match(counted, "FI") and not RefChip.names_match(counted, "nope")
			and not RefChip.names_match(counted, ""), "a counted chip knows when a search matches one of its refs")
	probe.queue_free()

	# Drawn chips: the newest row of repo-5 carries main.
	# The refs can land after the rows.
	expect(await wait_until(func() -> bool: return not list.chip_rects(0).is_empty()), "the newest row draws its chips")
	var hits: Array = list.chip_rects(0)
	if not hits.is_empty():
		var center: Vector2 = (hits[0][0] as Rect2).get_center()
		var target: Dictionary = list.label_at(0, center)
		expect(String(target.get("name", "")).begins_with("refs/heads/"), "a chip gives its ref: %s" % [target])
		expect(not list.more_at(0, center), "a ref chip is not +N")

	# The popover: every ref, a row's menu goes to the History view's signal
	# and opens over the popover, which stays until an entry runs.
	var popover: RefsPopover = history.refs_popover()
	var asked: Array[Dictionary] = []
	var on_menu: Callable = func(label: Dictionary, _at: Vector2, over: Window) -> void:
		if over == popover:
			asked.append(label)
	history.label_menu_requested.connect(on_menu)
	popover.open_at([long, TOPIC, ONLY_REMOTE, TAG], Vector2(100, 100), "fix")
	expect(popover.visible, "a counted chip opens the popover")
	expect_eq(popover.names(), PackedStringArray([long["name"], "topic", "origin/fix", "v1.0"]), "it lists every ref")
	expect(popover.line(2).prefix_string == "origin/" and popover.line(2).name_string == "fix"
			and popover.line(0).prefix_string == "feature/", "the folder or remote before the last / is apart (muted)")
	expect_eq(popover.line(2).marked, "fix", "the search's text goes to the rows to mark")
	var other_named: Dictionary = TOPIC.duplicate()
	other_named["remotes"] = ["origin/topic", "upstream/old-topic"]
	expect_eq(RefsPopover.other_remotes(other_named), PackedStringArray(["upstream/old-topic"]),
			"a remote branch of the same name goes unsaid, one of another name is listed")
	var chip_width: float = float(popover.get_theme_constant(&"max_width", RefChip.THEME_TYPE))
	var half: float = popover.get_parent().get_viewport().get_visible_rect().size.x * RefsPopover.MAX_WIDTH_SHARE
	var long_width: float = popover.line(0).get_combined_minimum_size().x
	expect(long_width > chip_width and long_width <= half + 0.5,
			"a long name is cut only at half the window: %.0f (chip %.0f, half %.0f)" % [long_width, chip_width, half])
	await get_tree().process_frame
	expect(popover.row_button(0).has_focus() and not popover.row_button(0).has_focus(true),
			"the first row has the keys but shows no outline")
	popover.choose(3)
	expect(popover.visible, "choosing a ref keeps the popover")
	await get_tree().process_frame
	expect(asked.size() == 1 and String(asked[0]["name"]) == "refs/tags/v1.0",
			"and asks for that ref's menu over it: %s" % [asked])
	var ref_menu: PopupMenu = page.context_menu()
	expect(ref_menu.visible and ref_menu.get_parent() == popover, "the menu opens over the popover")
	expect(popover.visible, "which stays open under the menu")
	expect(&"tag.push" in page.menu_ids(), "the fixture's tag gets its menu: %s" % [page.menu_ids()])
	expect(not ref_menu.is_item_separator(0), "with no title row naming the ref: %s" % [ref_menu.get_item_text(0)])
	page.close_menu()
	await get_tree().process_frame
	expect(popover.visible, "closing the menu leaves the popover")
	popover.choose(3)
	await get_tree().process_frame
	expect(page.press_menu_id(&"compare.with_current"), "an entry runs from the menu")
	expect(not popover.visible, "running an entry closes the popover")
	await get_tree().process_frame
	expect(ref_menu.get_parent() != popover, "and the menu goes back to its view")
	page.show_view(WorktreeView.View.HISTORY)
	history.label_menu_requested.disconnect(on_menu)

	# A commit on many branches: the rows scroll, the tooltip is cut.
	var many: Array = []
	for i: int in 60:
		many.append({"name": "topic-%d" % i, "kind": "branch", "is_head": false, "remote": "", "remotes": []})
	popover.open_at(many, Vector2(100, 100))
	await get_tree().process_frame
	var window: Vector2 = popover.get_parent().get_viewport().get_visible_rect().size
	expect(popover.names().size() == 60 and popover.size.y < window.y * 0.6,
			"sixty branches fit in the window: %d of %d" % [popover.size.y, window.y])
	popover.row_button(59).grab_focus()
	await get_tree().process_frame
	expect(popover.row_button(59).get_global_rect().end.y <= popover.size.y, "and the keys reach the last one")
	popover.hide()
	expect_eq(RefChip.group_tooltip(many).get_slice_count("\n"), RefChip.TOOLTIP_NAMES + 1, "twenty names, then how many more")


func _check_details(list: CommitList, history: HistoryView, page: RepoTab) -> void:
	var details: CommitDetails = history.details()
	list.select_only(0)
	var row: Dictionary = list.row_data(0)
	expect(await wait_until(func() -> bool: return details.commit_oid() == String(row["hash"])),
			"the newest commit's details load")
	var people: Array[Dictionary] = details.people()
	expect(not people.is_empty() and String(people[0]["name"]) == String(row["author"]) and String(people[0]["role"]) == "",
			"the first card is the author: %s" % [people])
	for person: Dictionary in people:
		expect(String(person["role"]) in ["", "co-author", "committer"], "a card's role: %s" % [person])
	var chips: Array[RefChip] = details.ref_chips()
	var names: PackedStringArray = PackedStringArray()
	for chip: RefChip in chips:
		names.append(String(chip.label["name"]))
	expect("main" in names, "the details show the commit's refs: %s" % [names])
	var asked: Array[Dictionary] = []
	var on_menu: Callable = func(label: Dictionary, _at: Vector2, _over: Window) -> void: asked.append(label)
	history.label_menu_requested.connect(on_menu)
	if not chips.is_empty():
		var click: InputEventMouseButton = InputEventMouseButton.new()
		click.button_index = MOUSE_BUTTON_LEFT
		click.pressed = true
		chips[0].gui_input.emit(click)
	expect(asked.size() == 1 and String(asked[0]["name"]).begins_with("refs/"),
			"clicking a chip asks for its ref's menu: %s" % [asked])
	page.close_menu()
	history.label_menu_requested.disconnect(on_menu)

	# Past six refs the details fold them as the rows do.
	var header: CommitHeader = details.header()
	var many: Array = [MAIN_LABEL]
	for i: int in 4:
		var branch: Dictionary = TOPIC.duplicate()
		branch["name"] = "topic-%d" % i
		many.append(branch)
	many.append_array([TAG, TAG_2])
	header._show_refs(many)
	var folded: Array[RefChip] = header.ref_chips()
	expect(folded.size() == 3 and String(folded[0].label["name"]) == "main" and folded[1].labels.size() == 4
			and folded[2].labels.size() == 2, "seven refs fold into main and two counted chips")
	var chip_click: InputEventMouseButton = InputEventMouseButton.new()
	chip_click.button_index = MOUSE_BUTTON_LEFT
	chip_click.pressed = true
	if folded.size() > 1:
		folded[1].gui_input.emit(chip_click)
	expect(header.refs_popover().visible and header.refs_popover().names().size() == 4,
			"a counted chip opens the popover of its refs")
	header.refs_popover().hide()
	header._show_refs(many.slice(0, 6))
	expect_eq(header.ref_chips().size(), 6, "six refs are all shown by name")


## The history search bindings: "app" matches the two newest of
## "Improve app", "Add app", "Initial commit".
func _check_search(session: RepoSession, list: CommitList) -> void:
	var signals: Array[int] = [0]
	var count: Callable = func() -> void: signals[0] += 1
	session.search_changed.connect(count)
	expect(session.search_info().is_empty(), "no search to start with")
	session.search_commits("APP")
	expect(await wait_until(func() -> bool: return bool(session.search_info().get("done", false))),
			"the search finishes: %s" % [session.search_info()])
	expect(signals[0] > 0, "search_changed is emitted")
	var info: Dictionary = session.search_info()
	expect_eq(int(info["matches"]), 2, "two subjects contain app")
	expect_eq(int(info["searched"]), 3, "every row is searched")
	expect_eq(String(info["query"]), "APP", "the query is kept as typed")
	var flags: Array[bool] = []
	for row: Dictionary in session.graph_rows(0, 3):
		flags.append(bool(row["match"]))
	expect_eq(flags, [true, true, false] as Array[bool], "graph rows carry the match flag")
	expect_eq(session.next_match(0, true), 1, "next match")
	expect_eq(session.next_match(1, true), 0, "the next match wraps to the top")
	expect_eq(session.next_match(0, false), 1, "the previous match wraps to the bottom")
	expect_eq(session.next_match(2, false), 1, "from a row that is not a match")
	expect_eq(session.search_match_index(1), 1, "row 1 is the second match")
	expect_eq(session.search_match_index(2), -1, "row 2 is no match")
	expect_eq(session.search_overview(6), PackedByteArray([1, 1, 1, 1, 0, 0]),
			"the overview marks the top two of three rows")
	var oid: String = list.hash_at(2)
	session.search_commits(ShortHash.of(oid))
	expect(await wait_until(func() -> bool: return bool(session.search_info().get("done", false))),
			"the hash search finishes")
	expect_eq(session.next_match(0, true), 2, "a hash prefix finds its commit")
	session.search_commits("zzz-none")
	expect(await wait_until(func() -> bool: return bool(session.search_info().get("done", false))),
			"a search without matches finishes")
	expect_eq(session.next_match(0, true), -1, "no match to go to")
	session.search_commits("")
	expect(await wait_until(func() -> bool: return session.search_info().is_empty()), "a blank query ends the search")
	session.search_changed.disconnect(count)


## The search field over the list: the first match is selected, Enter,
## Shift+Enter and F3 step, the header counts, other rows are dimmed.
## The cursor starts on "Add app" (row 1).
func _check_search_ui(history: HistoryView, list: CommitList, details: CommitDetails) -> void:
	var field: FilterField = history.search_field()
	# The searches before may have moved the cursor: put it back.
	if list.cursor != 1:
		list.select_only(1)
	expect(await wait_until(func() -> bool: return details.summary_text() == "Add app"),
			"the cursor starts on Add app: %s" % details.summary_text())
	expect(history.match_buttons().all(func(b: Button) -> bool: return not b.visible),
			"no match buttons without a search")
	list.grab_focus()
	press("Ctrl+F")
	expect(field.text_box().has_focus(), "Ctrl+F in History focuses the search")
	type_text("app")
	await get_tree().process_frame  # LineEdit reports text changes deferred
	expect(await wait_until(func() -> bool: return history.status_text() == "2/2"),
			"the selected commit is the second match: %s" % history.status_text())
	expect(history.match_buttons().all(func(b: Button) -> bool: return b.visible), "the match buttons show while searching")
	var strip: MarkStrip = list.match_strip()
	# The strip follows the search's progress, which can land after the count.
	expect(await wait_until(func() -> bool: return strip.visible), "the strip of matches shows")
	await get_tree().process_frame
	expect(strip.position.x + strip.size.x <= list.size.x and strip.position.x >= list.content_width(),
			"it sits beside the scroll bar, outside the rows (%s)" % strip.position)
	var marked: int = 0
	for flag: int in strip.overview():
		marked += flag
	expect(marked > 0, "it marks the matches")
	expect(strip.current >= 0.0, "the selected match is marked stronger")
	press("Enter")
	expect(await wait_until(func() -> bool: return list.cursor == 0), "Enter wraps to the first match")
	expect_eq(history.status_text(), "1/2", "the count follows")
	expect(await wait_until(func() -> bool: return details.summary_text() == "Improve app"),
			"the details show the match: %s" % details.summary_text())
	press("Shift+Enter")
	expect(await wait_until(func() -> bool: return list.cursor == 1), "Shift+Enter wraps back to the last match")
	press("F3")
	expect(await wait_until(func() -> bool: return list.cursor == 0), "F3 steps to the next match")
	field.set_text("initial")
	expect(await wait_until(func() -> bool: return list.cursor == 2),
			"the first match from the selected commit down is selected: %d" % list.cursor)
	expect(await wait_until(func() -> bool: return history.status_text() == "1/1"),
			"one match: %s" % history.status_text())
	expect(not bool(list.row_data(0).get("match", true)), "the other rows are not matches")
	expect(bool(list.row_data(2).get("match", false)), "the matching row is flagged")
	expect_eq(list.search_query(), "initial", "the list dims and highlights for the query")
	field.set_text("zzz-none")
	expect(await wait_until(func() -> bool: return history.status_text() == "No matches"),
			"no matches: %s" % history.status_text())
	expect_eq(field.get_node("%Count").theme_type_variation, &"FilterFieldCountError", "no matches is shown as an error")
	expect(not list.match_strip().visible, "no strip without matches")
	field.focus_text()
	press("Escape")
	expect_eq(field.text(), "", "Escape clears the search")
	expect(history.match_buttons().all(func(b: Button) -> bool: return not b.visible), "and they hide again")
	expect(await wait_until(func() -> bool: return history.status_text().is_empty()),
			"the count hides with the search: %s" % history.status_text())
	expect_eq(list.search_query(), "", "nothing is dimmed")
	press("Escape")
	expect(list.has_focus(), "a second Escape goes back to the list")


class DelayedHistory:
	extends HistoryView
	var report_parents: bool = false

	func _parent_rows() -> Dictionary:
		return super._parent_rows() if report_parents else {}


func _select_ready(history: HistoryView, row: int) -> bool:
	history._select(row)
	var oid: String = history.commit_list().hash_at(row)
	history.details().show_commit(oid)
	return await wait_until(func() -> bool: return history.details().commit_oid() == oid \
			and String(history.session.commit_info().get("oid", "")) == oid)


func _check_parents(page: RepoTab) -> void:
	var history: HistoryView = page.history()
	var list: CommitList = history.commit_list()
	var details: CommitDetails = history.details()
	expect(await _select_ready(history, 0), "parent source loads")
	var parent: String = list.hash_at(1)
	expect_eq(page.session.graph_parent_rows(0), {parent: 1}, "the bridge maps full parent OIDs to rows")
	expect(page.session.graph_parent_rows(-1).is_empty(), "negative source rows have no parents")
	expect(page.session.graph_parent_rows(3).is_empty(), "unreported source rows have no parents")
	expect(page.session.graph_parent_rows(2).is_empty(), "root rows have no parents")
	expect(Actions.get_action(&"history.go_to_parent").hidden, "the contextual action stays out of the palette")
	expect(not Actions.is_enabled(&"history.go_to_parent"), "there is no target between activations")
	expect(details.parent_links().is_empty(), "an ordinary commit shows no parent links")
	expect(not details.header().parents_group().visible, "an ordinary commit has no parent row")
	expect(await _select_ready(history, 2), "the root loads")
	expect(details.parent_links().is_empty(), "the root shows no parent links")
	expect(not details.header().parents_group().visible, "the root has no parent row")


## Runs after `_check_merge_parents`: row 0 is a merge, the only kind of
## commit whose details link to its parents.
func _check_parent_links(main: Main, page: RepoTab) -> void:
	var history: HistoryView = page.history()
	var list: CommitList = history.commit_list()
	var details: CommitDetails = history.details()
	expect(await _select_ready(history, 0), "the merge loads")
	var info: Dictionary = page.session.commit_info()
	var parents: PackedStringArray = info["parents"]
	expect_eq(details.parent_links().size(), 2, "a merge has two links")
	if details.parent_links().size() != 2:
		return
	var parent: String = parents[0]
	var row: int = int(page.session.graph_parent_rows(0)[parent])
	var link: LinkButton = details.parent_links()[0]
	expect_eq(link.text, ShortHash.of(parent), "the parent hash stays short")
	expect(link.tooltip_text.contains(parent), "the tooltip contains the full parent OID")
	expect_eq(link.focus_mode, Control.FOCUS_ALL, "parent links are keyboard accessible")
	link.grab_focus()
	press("Enter")
	expect(await wait_until(func() -> bool: return details.commit_oid() == parent), "Enter opens the parent")
	expect_eq(list.cursor, row, "Enter selects the actual graph row")
	expect_eq(String(page.commit_target().get("hash", "")), parent, "commit actions target the displayed parent")
	expect(list.has_focus(), "navigation returns focus to the commit list")
	expect(details.parent_links().is_empty(), "the ordinary parent shows no links")
	expect(await _select_ready(history, 0), "the merge loads again")
	var stale: LinkButton = details.parent_links()[1]
	list.select_only(row)
	stale.pressed.emit()
	expect_eq(list.cursor, row, "a link cannot navigate once its source is no longer selected")
	expect(await _select_ready(history, 0), "the source loads again")
	var query: String = String(info["summary"])
	history.search_field().set_text(query)
	expect(await wait_until(func() -> bool: return bool(page.session.search_info().get("done", false))), "search completes")
	details.parent_links()[0].grab_focus()
	press("Space")
	expect(await wait_until(func() -> bool: return list.cursor == row and details.commit_oid() == parent),
			"Space can navigate to a nonmatching parent")
	expect_eq(history.search_field().text(), query, "parent navigation preserves the query")
	expect_eq(page.session.search_match_index(list.cursor), -1, "the selected parent is not a search match")
	press("F3")
	expect(await wait_until(func() -> bool: return list.cursor == 0), "F3 still visits the original search matches")
	history.search_field().set_text("")
	expect(await _select_ready(history, 0), "the source is restored before switching tabs")
	var other: RepoTab = main.open_repo(fixtures_dir().path_join("repo-1"))
	expect(await wait_until(func() -> bool: return not other.history().details().commit_oid().is_empty()),
			"another session opens")
	details.parent_links()[0].pressed.emit()
	expect_eq(list.cursor, 0, "an inactive tab's link cannot navigate")
	expect_eq(other.history().commit_list().cursor, 0, "it cannot target the active tab either")
	main.close_tab(1)


func _check_merge_parents(page: RepoTab) -> void:
	var history: HistoryView = page.history()
	var session: RepoSession = page.session
	var previous: String = String(session.status().get("oid", ""))
	expect(session.pull("merge") >= 0, "the fixture's local remote can be merged")
	if not await wait_until(func() -> bool: return session.graph_row_count() == 5 \
			and not String(session.status().get("oid", "")).is_empty() \
			and String(session.status().get("oid", "")) != previous):
		expect(false, "the fixture merge finishes")
		return
	expect(await _select_ready(history, 0), "the merge details load")
	var parents: PackedStringArray = session.commit_info()["parents"]
	expect_eq(parents.size(), 2, "the fixture has two merge parents")
	var rows: Dictionary = session.graph_parent_rows(0)
	expect_eq(rows.size(), parents.size(), "both merge parents resolve independently")
	for index: int in parents.size():
		expect(await _select_ready(history, 0), "the merge is reselected")
		var links: Array[LinkButton] = history.details().parent_links()
		expect_eq(links.size(), 2, "both parents have links")
		if links.size() != 2:
			return
		expect(links[index].tooltip_text.contains(parents[index]), "links preserve Git parent order")
		links[index].pressed.emit()
		expect(await wait_until(func() -> bool: return history.details().commit_oid() == parents[index]),
				"each merge parent opens its own details")
		expect_eq(history.commit_list().cursor, int(rows[parents[index]]), "the mapped parent row is selected")
		expect_eq(String(page.commit_target().get("hash", "")), parents[index], "actions follow each merge parent")


func _queue_delayed(history: HistoryView, target: String) -> void:
	history._parent_action_source = history.details().commit_oid()
	history._parent_action_oid = target
	history._parent_action_session = history.session
	expect(history.can_go_to_parent(), "the delayed request has valid source context")
	history.go_to_parent()
	history._clear_parent_action()


func _check_pending_parents(page: RepoTab) -> void:
	var scene: PackedScene = load("res://app/history/history_view.tscn") as PackedScene
	var history: HistoryView = scene.instantiate() as HistoryView
	# The new script builds its own indicator: free the first one.
	var orphan: LoadingIndicator = history.loading_indicator()
	history.set_script(DelayedHistory)
	orphan.free()
	add_child(history)
	history.session = page.session
	expect(await _select_ready(history, 0), "the delayed view loads real merge metadata")
	var parents: PackedStringArray = page.session.commit_info()["parents"]
	if parents.size() != 2:
		history.session = null
		history.queue_free()
		return
	var target: String = parents[1]
	var destination: int = int(page.session.graph_parent_rows(0)[target])
	_queue_delayed(history, target)
	expect_eq(history._pending_parent_oid, target, "an unreported parent stays pending")
	expect_eq(history.commit_list().cursor, 0, "pending navigation leaves the source selected")
	history.commit_list().set("_row_count", 1)
	history.set("report_parents", true)
	history._on_graph_changed(0, 5)
	expect_eq(history.commit_list().cursor, destination, "reporting the parent resolves the pending jump")
	expect(history._pending_parent_oid.is_empty(), "the pending request is consumed")
	expect(await _select_ready(history, 0), "the delayed source is restored")
	history.set("report_parents", false)
	_queue_delayed(history, target)
	history._select(1)
	expect(history._pending_parent_oid.is_empty(), "competing selection cancels pending navigation")
	history.set("report_parents", true)
	history._on_graph_changed(0, 5)
	expect_eq(history.commit_list().cursor, 1, "later graph progress cannot steal selection")
	expect(await _select_ready(history, 0), "the source is restored for reset")
	history.set("report_parents", false)
	_queue_delayed(history, target)
	history._on_graph_reset()
	expect(history._pending_parent_oid.is_empty(), "a graph reset cancels navigation")
	expect_eq(history.commit_list().cursor, -1, "a reset clears the stale row selection")
	history._on_graph_loaded(5, "")
	expect(await _select_ready(history, 0), "the source is restored after the reset")
	var notices: Array[String] = []
	history.notice.connect(func(_title: String, message: String) -> void: notices.append(message))
	_queue_delayed(history, target)
	history._on_graph_loaded(5, "")
	expect_eq(notices.size(), 1, "an unavailable parent produces one explanation")
	expect_eq(history.commit_list().cursor, 0, "an unavailable parent preserves selection")
	expect_eq(history.details().commit_oid(), String(page.session.commit_info()["oid"]),
			"an unavailable parent preserves the displayed commit")
	history._try_parent_navigation()
	expect_eq(notices.size(), 1, "completed requests do not repeat notices")
	history._graph_loading = true
	_queue_delayed(history, target)
	history.hide()
	expect(history._pending_parent_oid.is_empty(), "hiding the view cancels navigation")
	history.show()
	_queue_delayed(history, target)
	history.session = null
	expect(history._pending_parent_oid.is_empty(), "switching sessions cancels navigation")
	expect(history.details().parent_links().is_empty(), "switching sessions clears stale links")
	history.queue_free()
	await get_tree().process_frame


func _diff_has(diff: DiffView, needle: String) -> bool:
	for i: int in diff.row_count():
		if diff.line_text(i).contains(needle):
			return true
	return false
