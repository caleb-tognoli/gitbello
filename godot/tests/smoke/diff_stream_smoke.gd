extends SmokeTest
## History's All files mode, the stream of cards (`DiffStream`,
## docs/DIFF_VIEW.md), on a commit built here in the fixtures folder: forty
## changed files, a Folded files group, two images, a Markdown file and a
## rename. Checks the cards on screen, the sticky header mid-card and pushed
## up at a card's end, the pool (cards on screen plus one), collapsed cards,
## the group closed and open, a card's height changing without the top
## moving, the image card's height rule and a reused panel never reaching
## the card it showed before, and middle-click autoscroll from anywhere over
## the stream (a collapsed card, a header, a card still loading) going on past
## the card it started on. Scrolling a big commit is timed by
## `tests/perf/stream_bench.tscn`. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILES: int = 40

## The files header's height, which every card header matches.
var _band: float = 0.0
var _mouse_entered: bool = false


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("diff_stream_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("stream-many")
	_build_repo(repo)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository loads")
	var groups: Array[Dictionary] = [{"name": "Lockfiles", "patterns": PackedStringArray(["*.lock"]), "on": true}]
	expect_eq(session.set_global_folded(groups), "", "the group saves")
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	if not Core.history_all_files():
		Actions.run_action(&"history.all_files")
	expect(details.all_files(), "All files mode is on")
	var stream: DiffStream = details.stream()
	expect(stream.is_visible_in_tree(), "the stream shows")
	expect(not details.diff_panel().is_visible_in_tree(), "the one-file panel hides")
	details.show_commit(_git(repo, ["rev-parse", "HEAD"]))
	# 40 files, the image pair, the Markdown file, the rename, the group row.
	var expected: int = FILES + 4 + 1
	expect(await wait_until(func() -> bool: return stream.entry_count() == expected),
			"every file and the group row are entries: %d" % stream.entry_count())
	expect(await wait_until(func() -> bool: return _shown_ready(stream)), "the cards on screen load")
	await get_tree().process_frame

	var header: float = stream.shown_panels()[0].header_height()
	expect(header > 10.0, "the cards have a header: %.1f" % header)
	_band = details.files_header().size.y
	expect(is_equal_approx(header, _band), "a card's header is as tall as the files header: %.1f, %.1f" % [header, _band])
	_check_shown(stream, "at the top")

	# Cards end flush on their last line; one wider than the view keeps room
	# under it for its sideways bar (in a window wide enough for f02's lines).
	var small_window: Vector2i = get_window().size
	get_window().size = Vector2i(1600, 1000)
	await get_tree().process_frame
	var row_height: float = float(stream.get_theme_constant(&"row_height", DiffView.DIFF_THEME_TYPE))
	var wide: int = stream.entry_of_file(stream.file_of_path("f01.txt"))
	stream.scroll_to_entry(wide)
	expect(await wait_until(func() -> bool:
		var panel: DiffPanel = stream.panel_of_entry(wide)
		return _ready_entry(stream, wide) and panel != null and panel.card_bar_room() > 0.0),
			"a card wider than the view shows its sideways bar")
	var bar: float = stream.panel_of_entry(wide).card_bar_room()
	expect(await wait_until(func() -> bool: return is_equal_approx(stream.entry_height(wide), header + _rows(stream, wide) * row_height + bar)),
			"and keeps room for it under its last line: %.1f" % stream.entry_height(wide))
	var narrow: int = wide + 1
	stream.set_scroll_offset(stream.entry_top(narrow) - stream.size.y / 2.0)
	expect(await wait_until(func() -> bool: return _ready_entry(stream, narrow) and stream.panel_of_entry(narrow) != null),
			"the next card shows")
	await get_tree().process_frame
	expect(is_equal_approx(stream.entry_height(narrow), header + _rows(stream, narrow) * row_height),
			"a card as narrow as the view ends on its last line: %.1f" % stream.entry_height(narrow))
	var above_panel: DiffPanel = stream.panel_of_entry(narrow - 1)
	var narrow_panel: DiffPanel = stream.panel_of_entry(narrow)
	expect(above_panel != null and is_equal_approx(narrow_panel.position.y, above_panel.position.y + above_panel.size.y),
			"the next header follows the card's end flush: %.1f after %s" % [narrow_panel.position.y,
			str(Rect2(above_panel.position, above_panel.size)) if above_panel != null else "no panel"])
	expect(narrow_panel.card_top_line(), "with the line between files on its top edge")
	get_window().size = small_window
	stream.scroll_to_entry(0)
	await get_tree().process_frame
	_check_shown(stream, "at the top")
	expect_eq(stream.top_entry(), 0, "the first card is at the top")

	# The group row: closed, its files are not cards; open, they are.
	var group: int = stream.group_entry("Lockfiles")
	expect(group >= 0, "the group has a row")
	expect(not bool(stream.entry(group).get("open", true)), "closed")
	expect_eq(stream.file_of_path("Cargo.lock"), -1, "a closed group's files are not in the scroll")
	stream.click_group(group)
	expect(await wait_until(func() -> bool: return stream.file_of_path("Cargo.lock") >= 0),
			"a click opens the group: its files are cards")
	expect_eq(stream.entry_count(), expected + 2, "two more entries")
	var group_row: int = details.file_list().group_row("Lockfiles")
	expect(bool(details.file_list().row(group_row).get("open", false)), "the list's group opens too")
	# The line between files: over the group row after a card, over the
	# card after the group row.
	stream.set_scroll_offset(stream.entry_top(group) - stream.size.y / 3.0)
	expect(await wait_until(func() -> bool: return stream.panel_of_entry(group + 1) != null), "the group's first card shows")
	await get_tree().process_frame
	expect(stream.draws_group_line(group), "a line over the group row")
	expect(stream.panel_of_entry(group + 1).card_top_line(), "and over the card after it")
	_check_shown(stream, "around the group row")
	stream.click_group(stream.group_entry("Lockfiles"))
	expect(await wait_until(func() -> bool: return stream.file_of_path("Cargo.lock") == -1), "and closes")

	# Mid-card, the card's header stays at the top.
	var mid: int = _first_tall_card(stream, header)
	expect(mid >= 0, "a card taller than the view's half")
	stream.set_scroll_offset(stream.entry_top(mid) + stream.entry_height(mid) / 2.0)
	await get_tree().process_frame
	expect_eq(stream.top_entry(), mid, "the card is under the sticky header")
	var mid_panel: DiffPanel = stream.panel_of_entry(mid)
	expect(mid_panel != null and is_equal_approx(mid_panel.position.y, 0.0),
			"its header is pinned at the top: %s" % (str(mid_panel.position.y) if mid_panel != null else "no panel"))
	expect(mid_panel != null and mid_panel.view().scroll_offset() > 0.0, "its lines scrolled under it")
	expect(mid_panel != null and mid_panel.card_bottom_line(), "a pinned header keeps the line over its lines")
	_check_shown(stream, "mid-card")

	# At the card's end the next card pushes its header up (scrolled there
	# again until the heights settle: a card's sideways bar, found when it
	# shows, takes its room a frame or more later).
	expect(await wait_until(func() -> bool:
		var want: float = stream.entry_top(mid + 1) - header / 2.0
		if not is_equal_approx(stream.scroll_offset(), want):
			stream.set_scroll_offset(want)
			return false
		var pushed: DiffPanel = stream.panel_of_entry(mid)
		var following: DiffPanel = stream.panel_of_entry(mid + 1)
		return pushed != null and following != null and is_equal_approx(pushed.position.y, -header / 2.0) \
				and is_equal_approx(following.position.y, header / 2.0)),
			"the next card pushes the header up: %s, the next at %s" % [
			str(stream.panel_of_entry(mid).position.y) if stream.panel_of_entry(mid) != null else "no panel",
			str(stream.panel_of_entry(mid + 1).position.y) if stream.panel_of_entry(mid + 1) != null else "no panel"])
	expect(not stream.panel_of_entry(mid).card_top_line() and stream.panel_of_entry(mid + 1).card_top_line(),
			"the line between files rides up with the next header")
	expect(not stream.panel_of_entry(mid).card_bottom_line(), "the pushed header draws no second line over it")

	# Scrolling the whole stream keeps the pool at the cards on screen plus one.
	var most_shown: int = 0
	# Earlier steps may have shown more cards at once (the open group's small
	# ones): only scrolling's own peak is checked here.
	var peak_before: int = stream.peak_pool_size()
	var offset: float = 0.0
	while offset <= stream.max_scroll_offset():
		stream.set_scroll_offset(offset)
		await get_tree().process_frame
		most_shown = maxi(most_shown, stream.shown_panels().size())
		expect(stream.pool_size() <= stream.shown_panels().size() + DiffStream.SPARE_PANELS,
				"pool %d for %d cards at %.0f" % [stream.pool_size(), stream.shown_panels().size(), offset])
		offset += stream.size.y * 0.7
	expect(stream.peak_pool_size() <= maxi(peak_before, most_shown + DiffStream.SPARE_PANELS),
			"peak pool %d, at most %d cards on screen (%d before scrolling)" % [stream.peak_pool_size(), most_shown, peak_before])
	_check_shown(stream, "at the end")

	# Images: a small one gets the least height, a tall one the view's.
	var small: int = stream.entry_of_file(stream.file_of_path("small.png"))
	var tall: int = stream.entry_of_file(stream.file_of_path("tall.png"))
	stream.scroll_to_entry(small)
	expect(await wait_until(func() -> bool: return _ready_entry(stream, small) and _ready_entry(stream, tall)),
			"the images load")
	await get_tree().process_frame
	var least: float = float(stream.get_theme_constant(&"image_min_height", DiffStream.THEME_TYPE))
	expect(is_equal_approx(stream.entry_height(small) - header, least),
			"a small image's card is image_min_height: %.1f" % (stream.entry_height(small) - header))
	expect(is_equal_approx(stream.entry_height(tall) - header, stream.size.y - header),
			"a tall image's card is the view's height: %.1f of %.1f" % [stream.entry_height(tall), stream.size.y])
	var image_panel: DiffPanel = stream.panel_of_entry(small)
	expect(image_panel != null and image_panel.image_view().is_visible_in_tree(), "the image card shows the image viewer")

	# A collapsed card is its header; a card above the view changing keeps the top.
	var target: int = stream.entry_of_file(stream.file_of_path("f20.txt"))
	stream.set_scroll_offset(stream.entry_top(target) + 7.0)
	await get_tree().process_frame
	var above: int = stream.entry_of_file(stream.file_of_path("f05.txt"))
	var gen: int = session.stream_generation("commit")
	session.set_stream_collapsed("commit", gen, int(stream.entry(above)["file"]), true)
	expect(await wait_until(func() -> bool: return is_equal_approx(stream.entry_height(above), header)),
			"a collapsed card is its header")
	expect_eq(stream.top_entry(), target, "the top card stays when a card above shrinks")
	expect(is_equal_approx(stream.scroll_offset() - stream.entry_top(target), 7.0),
			"at the same offset in it: %.1f" % (stream.scroll_offset() - stream.entry_top(target)))
	session.set_stream_collapsed("commit", gen, int(stream.entry(above)["file"]), false)
	expect(await wait_until(func() -> bool: return stream.entry_height(above) > header), "expanded again")
	expect_eq(stream.top_entry(), target, "the top card stays when it grows back")

	# Whole file on the top card: it grows, the top stays.
	expect(await wait_until(func() -> bool: return _ready_entry(stream, target)), "the top card loads")
	var before: float = stream.entry_height(target)
	var target_slot: String = String(stream.entry(target)["slot"])
	var top_panel: DiffPanel = stream.panel_of_entry(target)
	top_panel.whole_file_requested.emit(true)
	expect(await wait_until(func() -> bool: return stream.entry_height(target) > before),
			"Whole file makes the card taller: %.1f → %.1f" % [before, stream.entry_height(target)])
	expect_eq(stream.top_entry(), target, "the top card stays")
	expect(is_equal_approx(stream.scroll_offset() - stream.entry_top(target), 7.0), "at the same offset")
	var whole: float = stream.entry_height(target)
	top_panel.whole_file_requested.emit(false)
	# Back to the hunks (one row more than at first when the old side came
	# in meanwhile: it adds the row after the last hunk).
	var pad: float = top_panel.card_bar_room()
	expect(await wait_until(func() -> bool:
		var lines: int = int(session.slot_diff_info(target_slot).get("line_count", 0))
		var expected_height: float = header + lines * row_height + pad
		return stream.entry_height(target) < whole and is_equal_approx(stream.entry_height(target), expected_height)),
			"and back to its hunks: %.1f, was %.1f" % [stream.entry_height(target), before])

	# A reused panel reaches only the card it shows now.
	stream.scroll_to_entry(0)
	await get_tree().process_frame
	var reused: DiffPanel = stream.panel_of_entry(0)
	var first_slot: String = stream.slot_of(reused)
	var first_lines: int = int(session.slot_diff_info(first_slot).get("line_count", 0))
	var far: int = stream.entry_of_file(stream.file_of_path("f30.txt"))
	stream.scroll_to_entry(far)
	await get_tree().process_frame
	expect(await wait_until(func() -> bool: return _ready_entry(stream, far)), "the far card loads")
	var far_panel: DiffPanel = stream.panel_of_entry(far)
	expect(far_panel == reused, "the first card's panel shows the far card")
	var far_slot: String = stream.slot_of(far_panel)
	expect(far_slot != first_slot, "on the far card's slot: %s" % far_slot)
	var far_lines: int = int(session.slot_diff_info(far_slot).get("line_count", 0))
	far_panel.expand_requested.emit(0, "all")
	expect(await wait_until(func() -> bool: return int(session.slot_diff_info(far_slot).get("line_count", 0)) > far_lines),
			"a gap opens on the far card")
	far_panel.load_full_requested.emit()
	await get_tree().process_frame
	expect_eq(int(session.slot_diff_info(first_slot).get("line_count", 0)), first_lines,
			"the first card's slot is untouched")

	# Collapse all and Expand all: every card, then back.
	Actions.run_action(&"history.collapse_all")
	expect(await wait_until(func() -> bool: return is_equal_approx(stream.content_height(),
			(stream.entry_count() - 1) * header + _group_height(stream))), "Collapse all leaves the headers")
	stream.set_scroll_offset(stream.entry_top(10))
	await get_tree().process_frame
	var lined: int = 0
	for panel: DiffPanel in stream.shown_panels():
		lined += 1 if panel.card_top_line() else 0
	expect_eq(lined, stream.shown_panels().size() - 1, "a line between every two collapsed headers")
	_check_shown(stream, "collapsed")
	await _check_autoscroll(stream, 10, header * 0.5, "a collapsed card")
	Actions.run_action(&"history.expand_all")
	expect(await wait_until(func() -> bool: return stream.entry_height(0) > header), "Expand all opens them")
	# A card just scrolled to, its lines not read yet, then one's header.
	stream.set_scroll_offset(stream.entry_top(20))
	await _check_autoscroll(stream, 20, header + 4.0, "a card still loading")
	expect(await wait_until(func() -> bool: return _shown_ready(stream)), "the cards there load")
	stream.scroll_to_entry(3)
	await _check_autoscroll(stream, 3, header * 0.5, "a header")
	await _check_sideways(stream, wide, header)
	expect(Core.history_all_files(), "the mode is saved")

	Actions.run_action(&"history.all_files")
	expect(not Core.history_all_files(), "All files mode off again")
	expect(not stream.is_visible_in_tree(), "the stream hides")
	expect(details.diff_panel().is_visible_in_tree(), "the one-file panel is back")
	expect_eq(session.set_global_folded([] as Array[Dictionary]), "", "the group goes")
	main.queue_free()
	await get_tree().process_frame


## A middle click `down` pixels into card `index` (at the view's top) scrolls
## the stream, past that card.
func _check_autoscroll(stream: DiffStream, index: int, down: float, what: String) -> void:
	var auto: AutoScroll = AutoScroll.of(get_viewport())
	stream.set_scroll_offset(stream.entry_top(index))
	await get_tree().process_frame
	var at: Vector2 = stream.global_position + Vector2(stream.size.x * 0.5, stream.entry_y(index) + down)
	_middle_click(at)
	expect(auto.is_sticky() and auto.target() == stream, "a middle click on %s scrolls the stream: %s" % [what, auto.target()])
	expect_eq(auto.pointing(), Vector2i.ZERO, "the cursor points nowhere yet")
	_move(at + Vector2(0.0, 200.0))
	expect(await wait_until(func() -> bool: return stream.top_entry() > index + 2, 10_000),
			"and goes on past %s: %d" % [what, stream.top_entry()])
	expect(auto.is_active(), "still scrolling once the card is off screen")
	expect_eq(auto.pointing(), Vector2i.DOWN, "the cursor points down")
	auto.stop()
	expect_eq(auto.pointing(), Vector2i.ZERO, "and nowhere once stopped")


## Over a card wider than the view the lines go sideways and the stream down.
func _check_sideways(stream: DiffStream, index: int, header: float) -> void:
	var auto: AutoScroll = AutoScroll.of(get_viewport())
	stream.scroll_to_entry(index)
	expect(await wait_until(func() -> bool:
		var panel: DiffPanel = stream.panel_of_entry(index)
		return _ready_entry(stream, index) and panel != null and panel.card_bar_room() > 0.0), "the wide card shows")
	await get_tree().process_frame
	var view: DiffView = stream.panel_of_entry(index).view()
	view.scroll_by(Vector2(-view.h_scroll(), 0.0))
	var before: float = stream.scroll_offset()
	var at: Vector2 = view.global_position + Vector2(view.size.x * 0.3, header * 0.5)
	_middle_click(at)
	expect(auto.target() == stream and auto.side_target() == view, "the card goes sideways, the stream down")
	_move(at + Vector2(60.0, 0.0))
	expect(await wait_until(func() -> bool: return view.h_scroll() > 0.0, 5000), "to the right")
	expect_eq(auto.pointing(), Vector2i.RIGHT, "the cursor points right")
	expect_eq(stream.scroll_offset(), before, "the stream stays")
	_move(at + Vector2(60.0, 200.0))
	expect(await wait_until(func() -> bool: return auto.side_target() == null, 10_000), "the card leaves the screen")
	expect(auto.is_active() and auto.target() == stream, "the stream goes on")
	auto.stop()


func _move(at: Vector2) -> void:
	if not _mouse_entered:
		get_viewport().notify_mouse_entered()
		_mouse_entered = true
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	motion.global_position = at
	get_viewport().push_input(motion, true)


func _middle_click(at: Vector2) -> void:
	_move(at)
	for pressed: bool in [true, false]:
		var button: InputEventMouseButton = InputEventMouseButton.new()
		button.button_index = MOUSE_BUTTON_MIDDLE
		button.pressed = pressed
		button.position = at
		button.global_position = at
		get_viewport().push_input(button, true)


## Each card on screen: a panel on its entry's slot, over its part of the view.
func _check_shown(stream: DiffStream, where: String) -> void:
	var panels: Array[DiffPanel] = stream.shown_panels()
	expect(not panels.is_empty(), "cards show %s" % where)
	for panel: DiffPanel in panels:
		var index: int = stream.entry_of_file(stream.file_of(panel))
		expect(index >= 0, "a shown panel has a card %s" % where)
		expect_eq(stream.slot_of(panel), String(stream.entry(index).get("slot", "")), "on its card's slot %s" % where)
		expect(panel.is_card, "a card panel")
		expect(is_zero_approx(panel.position.x), "entry %d's card at the left edge %s: %.1f" % [index, where, panel.position.x])
		expect_eq(panel.card_top_line(), panel.position.y > 0.0, "entry %d's line between files %s" % [index, where])
		expect_eq(panel.card_tools().visible, not bool(stream.entry(index).get("collapsed", false)),
				"entry %d's diff controls only while open %s" % [index, where])
		expect(panel.position.y < stream.size.y and panel.position.y + panel.size.y > 0.0,
				"panel of entry %d on screen %s" % [index, where])
		# Its header (pinned, collapsed or scrolling) is the files header's
		# height with its row centred in it.
		var band: Rect2 = panel.header_panel().get_global_rect()
		var path: Control = panel.header_panel().find_child("DiffPath", true, false) as Control
		expect(is_equal_approx(band.size.y, _band), "entry %d's header is %.1f tall %s, the files header %.1f" % [index, band.size.y, where, _band])
		expect(absf(path.get_global_rect().get_center().y - band.get_center().y) <= 1.0,
				"entry %d's path centred in its header %s: %s in %s" % [index, where, path.get_global_rect(), band])
	expect(stream.pool_size() <= panels.size() + DiffStream.SPARE_PANELS,
			"pool %d for %d cards %s" % [stream.pool_size(), panels.size(), where])


func _shown_ready(stream: DiffStream) -> bool:
	var panels: Array[DiffPanel] = stream.shown_panels()
	if panels.is_empty():
		return false
	for panel: DiffPanel in panels:
		if not _ready_entry(stream, stream.entry_of_file(stream.file_of(panel))):
			return false
	return true


## Entry `index`'s lines (unified).
func _rows(stream: DiffStream, index: int) -> int:
	return int(stream.session.slot_diff_info(String(stream.entry(index)["slot"])).get("line_count", 0))


static func _ready_entry(stream: DiffStream, index: int) -> bool:
	return String(stream.entry(index).get("state", "")) == "ready"


## The first file card taller than half the view, or -1.
static func _first_tall_card(stream: DiffStream, header: float) -> int:
	for index: int in stream.entry_count():
		if String(stream.entry(index).get("kind", "")) == "file" and _ready_entry(stream, index) \
				and stream.entry_height(index) - header > stream.size.y * 0.5 and index + 1 < stream.entry_count():
			return index
	return -1


static func _group_height(stream: DiffStream) -> float:
	return float(stream.get_theme_constant(&"row_height", VirtualList.THEME_TYPE))


## 40 text files changed in the middle, two images, a Markdown file, a
## rename and two lockfiles.
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join("web"))
	_git(repo, ["init", "-q", "-b", "main"])
	for i: int in FILES:
		write_file(repo.path_join("f%02d.txt" % i), _lines(i, 60, -1))
	write_file(repo.path_join("guide.md"), "# Guide\n\nOne paragraph.\n\n## Setup\n\nRun it.\n")
	write_file(repo.path_join("old_name.txt"), _lines(99, 20, -1))
	_png(repo.path_join("small.png"), 24, 24, Color.RED)
	_png(repo.path_join("tall.png"), 16, 3000, Color.BLUE)
	_git(repo, ["add", "."])
	_commit(repo, "base")
	for i: int in FILES:
		# Small files near the top, then longer changes, so the cards differ.
		write_file(repo.path_join("f%02d.txt" % i), _lines(i, 60, 30 if i % 3 != 0 else 5))
	# One line wider than the view: f01's card gets a sideways bar.
	write_file(repo.path_join("f01.txt"), _lines(1, 60, 30).replace("line 31 edited", "line 31 edited" + " wide".repeat(80)))
	write_file(repo.path_join("guide.md"), "# Guide\n\nOne paragraph, longer now.\n\n## Setup\n\nRun it twice.\n")
	_git(repo, ["mv", "old_name.txt", "new_name.txt"])
	write_file(repo.path_join("new_name.txt"), _lines(99, 20, 10))
	_png(repo.path_join("small.png"), 24, 24, Color.GREEN)
	_png(repo.path_join("tall.png"), 16, 3000, Color.YELLOW)
	write_file(repo.path_join("Cargo.lock"), "lock\n")
	write_file(repo.path_join("web/yarn.lock"), "lock\n")
	_git(repo, ["add", "-A"])
	_commit(repo, "change everything")


## `count` lines of file `number`; line `changed` (when >= 0) and the five
## after it are rewritten.
static func _lines(number: int, count: int, changed: int) -> String:
	var out: PackedStringArray = PackedStringArray()
	for line: int in count:
		var edited: bool = changed >= 0 and line >= changed and line < changed + 5
		out.append("file %d line %d%s" % [number, line, " edited" if edited else ""])
	return "\n".join(out) + "\n"


static func _png(path: String, width: int, height: int, color: Color) -> void:
	var image: Image = Image.create_empty(width, height, false, Image.FORMAT_RGBA8)
	image.fill(color)
	image.save_png(path)


static func _commit(repo: String, message: String) -> void:
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", message])


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
