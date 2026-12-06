extends SmokeTest
## The Generated group of Folded files (docs/FOLDED_FILES.md) on a repository
## built here in the fixtures folder whose `.gitattributes` marks `*.g.cs`
## `linguist-generated`: the marked file folds with no setup, Folded files
## shows a fixed row (no rename, no pattern edits, ⋯ opens the file it comes
## from), its check box and the header's Stop folding here switch it off
## here, and Fold file… doesn't offer it. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FOLDED: Array[String] = ["a.rs", "[Generated 1 closed]"]
const UNFOLDED: Array[String] = ["a.rs", "api.g.cs"]


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("folded_generated_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("folded-generated")
	_build_repo(repo)
	var opened: PackedStringArray = PackedStringArray()
	var opener: Callable = RepoOps.opener
	RepoOps.opener = func(path: String) -> Error:
		opened.append(path)
		return OK

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	page.show_view(WorktreeView.View.CHANGES)
	var list: ChangeList = page.changes().list()
	expect(await wait_until(func() -> bool: return _describe(list) == FOLDED),
			"the marked file folds with no setup: %s" % [_describe(list)])

	Actions.run_action(&"repo.folded_files")
	var dialog: FoldedFilesDialog = main.folded_files_dialog()
	expect(dialog.visible, "Folded files opens")
	# Only the repository's section: other tests in the shard may leave global groups.
	var lines: PackedStringArray = dialog.lines()
	expect_eq(lines.slice(0, 3), PackedStringArray(["# folded-generated", "[on] Generated 1 · *.g.cs !keep.g.cs (fixed)",
			"# Every repository"]), "a fixed Generated row last in the repository's section: %s" % [lines])
	var row: FoldedGroupRow = dialog.generated_row()
	expect(row != null and row.is_fixed, "the row is fixed")
	expect(not row.name_field().editable, "its name can't be typed over")
	expect(not row.add_pattern_button().visible, "no + for patterns")
	expect(row.find_child("Remove", true, false) == null, "its chips have no ×")
	var source: Label = row.find_child("Source", true, false) as Label
	expect(source != null and source.text == "From .gitattributes (linguist-generated)", "a line says where they come from")
	expect_eq(row.badge_texts(), PackedStringArray(["1 changed file"]), "its count")
	expect_eq(row.menu_labels(), PackedStringArray(["Open .gitattributes"]), "⋯ opens the file")
	row.choose("open:0")
	expect(opened.size() == 1 and opened[0].replace("\\", "/").ends_with("folded-generated/.gitattributes"),
			"Open .gitattributes opens it: %s" % opened)
	expect_eq(dialog.group_rows("repo").size(), 0, "not one of the groups the window edits")

	# Its check box switches it off here, and on again.
	row.switch().button_pressed = false
	expect(await wait_until(func() -> bool: return _describe(list) == UNFOLDED), "off here, Changes unfolds")
	expect(not bool(session.folded_settings()["generated"]["on"]), "saved as off")
	expect(dialog.lines()[1].begins_with("[off] Generated"), "unchecked: %s" % dialog.lines())
	dialog.generated_row().switch().button_pressed = true
	expect(await wait_until(func() -> bool: return _describe(list) == FOLDED), "checked, it folds again")
	dialog.hide()

	# The header's Stop folding here switches it off too.
	list.grab_focus()
	list.select_only(list.group_row("Generated"))
	Actions.run_action(&"folded.off_here")
	expect(await wait_until(func() -> bool: return _describe(list) == UNFOLDED), "Stop folding here unfolds it")
	expect(not bool(session.folded_settings()["generated"]["on"]), "off here")
	expect_eq(session.set_generated_folded(true), "", "on again")
	expect(await wait_until(func() -> bool: return _describe(list) == FOLDED), "folded again")

	# Fold file… offers only the groups the window edits.
	list.select_only(session.change_index("a.rs"))
	Actions.run_action(&"folded.fold_file")
	var fold: FoldFileForm = main.fold_file_form()
	expect(fold.form().visible, "Fold file… opens")
	var group_choice: OptionButton = fold.form().field("group") as OptionButton
	var groups: PackedStringArray = PackedStringArray()
	for i: int in group_choice.item_count:
		groups.append(group_choice.get_item_text(i))
	expect(not ("Generated" in groups), "no Generated among its groups: %s" % groups)
	fold.form().hide()

	RepoOps.opener = opener
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


## Each row as text: a file's path, or `[name count open|closed]`.
static func _describe(list: FoldingFileList) -> Array[String]:
	var out: Array[String] = []
	for index: int in list.row_count():
		var data: Dictionary = list.row(index)
		if FoldingFileList.is_group(data):
			out.append("[%s %d %s]" % [String(data["name"]), int(data["count"]),
					"open" if bool(data["open"]) else "closed"])
		else:
			out.append(String(data.get("path", "")))
	return out


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join(".gitattributes"), "*.g.cs linguist-generated\nkeep.g.cs -linguist-generated\n")
	write_file(repo.path_join("a.rs"), "a\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "base"])
	write_file(repo.path_join("a.rs"), "changed\n")
	write_file(repo.path_join("api.g.cs"), "generated\n")


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
