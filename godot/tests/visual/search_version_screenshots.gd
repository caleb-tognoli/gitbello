extends Node
## The version Search reads (docs/SEARCH.md, "The version") in numbered shots,
## dark then light: the working copy; the picker from the field (drawn in),
## with a filter, a revision git knows (`HEAD~3`) and one it does not; a
## branch, a remote branch, a tag and a commit searched, each with a 2x crop of
## the field and of the preview's bar; the picker on a commit that is not a
## recent one; no match on a branch; Compare's picker with a typed revision;
## at the minimum window width a long branch's name in the chip (2x crop) and
## in "No matches in …"; and the toast after the searched branch is deleted
## outside. Each shot prints the version, the chip, both tooltips and, with the
## picker open, its rows. It builds its repositories in `<work>` (an empty
## folder) and deletes branches there: launch with `GITBELLO_CONFIG` set to a
## scratch file.
## Run: godot --path godot res://tests/visual/search_version_screenshots.tscn -- --work=<dir> --out=<dir>

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const LONG: String = "feature/checkout-redesign-with-saved-payment-methods-and-address-book"

var _out: String = ""
var _step: int = 1
var _search: SearchView = null
var _session: RepoSession = null
var _main: Main = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("search_version_screenshots: pass --work=<empty dir> --out=<dir> and set GITBELLO_CONFIG")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_build_repo(work)
	get_window().size = Vector2i(1400, 860)
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	var page: RepoTab = _main.open_repo(work.path_join("shop"))
	_session = page.session
	if not await _wait(func() -> bool: return _session.is_ready() and _session.branch_refs().size() >= 4):
		return
	var worktree: WorktreeView = page.active_view()
	_search = worktree.search()
	for theme_name: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme_name))
		if not await _theme_shots(worktree, work.path_join("shop"), "" if theme_name == "dark" else "-light"):
			return
	Actions.run_action(&"view.theme_dark")
	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


func _theme_shots(worktree: WorktreeView, repo: String, suffix: String) -> bool:
	var picker: ComparePicker = _search.version_button().picker()
	get_window().size = Vector2i(1400, 860)
	Actions.run_action(&"search.open")
	_search.set_scope({})
	if not await _query("timeout"):
		return false
	await _shot("working-copy" + suffix)
	await _crops("working-copy" + suffix)

	# The picker: every row, a filter, a known and an unknown revision.
	Actions.run_action(&"view.version")
	await _wait(func() -> bool: return picker.row_labels().size() > 8)
	await _shot("picker" + suffix, picker, _search.version_button())
	picker.set_filter("rel")
	await _wait(func() -> bool: return not picker.is_looking_up())
	await _shot("picker-filter" + suffix, picker, _search.version_button())
	picker.set_filter("HEAD~3")
	await _wait(func() -> bool: return not picker.row_labels().is_empty())
	await _shot("picker-revision" + suffix, picker, _search.version_button())
	picker.set_filter("v9.9")
	await _wait(func() -> bool: return not picker.is_looking_up())
	await _shot("picker-unknown" + suffix, picker, _search.version_button())
	picker.hide()

	# Each kind of version.
	for entry: Array in [["branch", "release/2.4"], ["remote-branch", "origin/main"], ["tag", "v2.3"]]:
		_search.version_button().open_picker()
		if not picker.choose_row(String(entry[1])):
			printerr("search_version_screenshots: no row %s: %s" % [entry[1], picker.row_labels()])
		if not await _settled():
			return false
		await _shot(String(entry[0]) + suffix)
		await _crops(String(entry[0]) + suffix)
	# A commit no branch's top 20 has, by its revision.
	_search.version_button().open_picker()
	picker.set_filter("release/2.4~1")
	picker.choose_selected()
	if not await _wait(func() -> bool: return not picker.visible) or not await _settled():
		return false
	await _shot("commit" + suffix)
	await _crops("commit" + suffix)
	_search.version_button().open_picker(_search.version_chip())
	await _shot("picker-current-commit" + suffix, picker, _search.version_chip())
	picker.hide()

	# No match, named.
	_search.set_scope({"oid": "refs/heads/release/2.4", "subject": "release/2.4"})
	if not await _query("nowhere to be found"):
		return false
	await _shot("no-match" + suffix)

	# The same picker in Compare.
	worktree.open_compare("main", "release/2.4", false)
	await _wait(func() -> bool: return String(_session.compare_info().get("state", "")) == "ready")
	Actions.run_action(&"compare.pick_right")
	var compare_picker: ComparePicker = worktree.compare().picker()
	compare_picker.set_filter("HEAD~3")
	await _wait(func() -> bool: return not compare_picker.row_labels().is_empty())
	await _shot("compare-picker-revision" + suffix, compare_picker, worktree.compare().bar_button("right"))
	compare_picker.hide()
	worktree.show_view(WorktreeView.View.SEARCH)

	# A long name at the minimum window width, then its branch deleted.
	get_window().size = get_window().min_size
	_search.set_scope({"oid": "refs/heads/" + LONG, "subject": LONG})
	if not await _query("timeout"):
		return false
	await _shot("long-name" + suffix)
	await _crops("long-name" + suffix)
	if not await _query("nowhere to be found"):
		return false
	await _shot("long-name-no-match" + suffix)
	if not await _query("timeout"):
		return false
	_git(repo, ["branch", "-D", LONG])
	_session.refresh()
	if not await _wait(func() -> bool: return _search.searched_rev().is_empty() and _search.can_replace()):
		return false
	await _shot("gone-toast" + suffix)
	_main.toasts().close_all()
	_git(repo, ["branch", LONG, "release/2.4"])
	_session.refresh()
	return await _wait(func() -> bool:
		return _session.branch_refs().any(func(ref: Dictionary) -> bool: return String(ref["short_name"]) == LONG))


func _query(text: String) -> bool:
	_search.field().set_text(text)
	return await _settled()


func _settled() -> bool:
	_search.run_now()
	if not await _wait(func() -> bool: return String(_search.info().get("state", "")) in ["done", "error"]):
		return false
	if int(_search.info().get("lines", 0)) > 0:
		return await _wait(func() -> bool:
			return String(_session.repo_search_preview_info().get("state", "")) not in ["", "loading"])
	return true


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("search_version_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window, with `picker` drawn in under `anchor`.
func _shot(file_name: String, picker: ComparePicker = null, anchor: Control = null) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if picker != null:
		if not picker.visible:
			printerr("search_version_screenshots: %s: the picker did not open" % file_name)
		var shown: Image = picker.get_texture().get_image()
		shown.convert(image.get_format())
		var under: Rect2 = anchor.get_global_rect()
		var at: Vector2i = Vector2i(Vector2(under.position.x, under.end.y))
		at.x = clampi(at.x, 0, maxi(0, image.get_width() - shown.get_width()))
		image.blend_rect(shown, Rect2i(Vector2i.ZERO, shown.get_size()), at)
		print("  ROWS %s | selected %s" % [", ".join(picker.row_labels()), picker.selected_label()])
	_save(image, file_name)
	var chip: VersionChip = _search.version_chip()
	print("  VERSION %s '%s' | chip %s | tooltip %s | count %s | empty %s" % [_search.searched_rev(),
			_search.searched_subject(), chip.text if chip.visible else "-",
			_search.version_button().get_tooltip().replace("\n", " | "), _search.field().count_text(),
			_search.empty_state().title() if _search.empty_state().visible else "-"])


## 2x crops of the field and of the preview's bar, one above the other.
func _crops(file_name: String) -> void:
	await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var parts: Array[Image] = []
	for control: Control in [_search.field(), _search.preview_bar()]:
		var part: Image = image.get_region(Rect2i(control.get_global_rect()).intersection(
				Rect2i(Vector2i.ZERO, image.get_size())))
		part.resize(part.get_width() * 2, part.get_height() * 2, Image.INTERPOLATE_NEAREST)
		parts.append(part)
	var sheet: Image = Image.create_empty(maxi(parts[0].get_width(), parts[1].get_width()),
			parts[0].get_height() + parts[1].get_height() + 12, false, image.get_format())
	sheet.blit_rect(parts[0], Rect2i(Vector2i.ZERO, parts[0].get_size()), Vector2i.ZERO)
	sheet.blit_rect(parts[1], Rect2i(Vector2i.ZERO, parts[1].get_size()), Vector2i(0, parts[0].get_height() + 12))
	_save(sheet, file_name + "-crop")


func _save(image: Image, file_name: String) -> void:
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT %s" % path)


## `shop`: `main` (24 commits, pushed to a bare `origin`), tag `v2.3`,
## `release/2.4` two commits on, a branch with a long name, and an
## uncommitted edit.
func _build_repo(work: String) -> void:
	var repo: String = work.path_join("shop")
	var file: String = repo.path_join("src/checkout/payment.gd")
	DirAccess.make_dir_recursive_absolute(file.get_base_dir())
	_git(repo, ["init", "-q", "-b", "main"])
	_write(file, "const RETRIES = 2\nconst TIMEOUT = 10\n\nfunc pay(order):\n\treturn send(order, TIMEOUT)\n")
	_write(repo.path_join("README.md"), "# Shop\n\nThe payment timeout is 10 seconds.\n")
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", "Add the checkout"])
	_git(repo, ["tag", "v2.3"])
	for step: String in ["Round totals to cents", "Show the cart's count", "Validate addresses", "Cache exchange rates",
			"Log declined cards", "Translate the receipt", "Sort orders by date", "Trim the product list",
			"Speed up the search index", "Keep the cart after sign-in", "Add gift cards", "Warn before leaving checkout",
			"Fix the total with two coupons", "Test the refund flow", "Rename the order states", "Paginate past orders",
			"Mail the invoice", "Hide sold-out items", "Limit login attempts", "Move the prices to a table",
			"Retry failed webhooks", "Update the packages", "Tidy the settings page"]:
		_git(repo, ["commit", "-q", "--allow-empty", "-m", step])
	_git(work, ["init", "-q", "--bare", "origin.git"])
	_git(repo, ["remote", "add", "origin", work.path_join("origin.git")])
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_git(repo, ["switch", "-q", "-c", "release/2.4", "main~21"])
	_write(file, "const RETRIES = 3\nconst TIMEOUT = 20\n\nfunc pay(order):\n\treturn send(order, TIMEOUT)\n")
	_git(repo, ["commit", "-q", "-a", "-m", "Raise the payment timeout for slow banks"])
	_write(file, "const RETRIES = 3\nconst TIMEOUT = 30\n\nfunc pay(order):\n\treturn send(order, TIMEOUT)\n")
	_git(repo, ["commit", "-q", "-a", "-m", "Give slow banks 30 seconds"])
	_git(repo, ["branch", LONG])
	_git(repo, ["switch", "-q", "main"])
	_write(file, "const RETRIES = 2\nconst TIMEOUT = 15\n\nfunc pay(order):\n\treturn send(order, TIMEOUT)\n")


func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _git(repo: String, args: Array) -> void:
	var full: PackedStringArray = PackedStringArray(["-C", repo, "-c", "user.name=Ada Rossi", "-c",
			"user.email=ada@example.com", "-c", "core.autocrlf=false"])
	full.append_array(PackedStringArray(args))
	if OS.execute("git", full) != 0:
		printerr("search_version_screenshots: git %s failed" % " ".join(PackedStringArray(args)))
